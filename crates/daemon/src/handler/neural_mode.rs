use mail_judge::{Email, Pile, Relationship};

#[cfg(any(feature = "local", test))]
const COST: [[f32; 3]; 3] = [[0.0, 6.0, 10.0], [2.0, 0.0, 4.0], [2.0, 1.0, 0.0]];
#[cfg(any(feature = "local", test))]
const SURE: f32 = 0.80;
#[cfg(any(feature = "local", test))]
const ALSO: f32 = 0.25;
#[cfg(any(feature = "local", test))]
const BODY_CHAR_LIMIT: usize = 2000;
#[cfg(feature = "local")]
const DEFAULT_MAX_LENGTH: usize = 384;
#[cfg(feature = "local")]
const MODEL_ENV: &str = "MXR_MODE_NEURAL_MODEL";
#[cfg(feature = "local")]
const MODEL_SUBDIR: &str = "mode-classifier";
#[cfg(feature = "local")]
const MODEL_FILE: &str = "model.onnx";
#[cfg(feature = "local")]
const TOKENIZER_FILE: &str = "tokenizer.json";
#[cfg(feature = "local")]
const MANIFEST_FILE: &str = "manifest.json";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct NeuralDecision {
    pub pile: Pile,
    pub sure: bool,
    pub second: Option<Pile>,
}

#[cfg(any(feature = "local", test))]
fn pile_at(index: usize) -> Pile {
    match index {
        0 => Pile::Messages,
        1 => Pile::Notices,
        _ => Pile::Newsletters,
    }
}

#[cfg(any(feature = "local", test))]
fn softmax3(logits: [f32; 3]) -> [f32; 3] {
    let max = logits.into_iter().fold(f32::NEG_INFINITY, f32::max);
    let exp = logits.map(|z| (z - max).exp());
    let sum: f32 = exp.into_iter().sum();
    if sum <= 0.0 || !sum.is_finite() {
        return [1.0 / 3.0; 3];
    }
    exp.map(|e| e / sum)
}

#[cfg(any(feature = "local", test))]
pub(super) fn decide_from_logits(logits: [f32; 3], messages_barred: bool) -> NeuralDecision {
    let probs = softmax3(logits);
    let expected = |home: usize| -> f32 {
        (0..3)
            .map(|truth| probs[truth] * COST[truth][home])
            .sum::<f32>()
    };
    let start = usize::from(messages_barred);
    let best = (start..3)
        .min_by(|a, b| expected(*a).total_cmp(&expected(*b)))
        .unwrap_or(1);
    let second = (start..3)
        .filter(|&home| home != best && probs[home] >= ALSO)
        .max_by(|a, b| probs[*a].total_cmp(&probs[*b]))
        .map(pile_at);
    NeuralDecision {
        pile: pile_at(best),
        sure: probs[best] >= SURE,
        second,
    }
}

#[cfg(any(feature = "local", test))]
fn truncate_chars(text: &str, limit: usize) -> &str {
    match text.char_indices().nth(limit) {
        Some((idx, _)) => &text[..idx],
        None => text,
    }
}

#[cfg(any(feature = "local", test))]
fn format_prompt(signs: &[&str], email: &Email<'_>) -> String {
    let body = truncate_chars(email.text.authored().trim(), BODY_CHAR_LIMIT);
    format!(
        "signs: {}\nfrom: {} <{}>\nsubject: {}\n{}",
        signs.join(" "),
        email.from_name.trim(),
        email.from_address.trim(),
        email.subject.trim(),
        body,
    )
}

#[cfg(feature = "local")]
mod runtime {
    use super::*;
    use ort::session::builder::GraphOptimizationLevel;
    use ort::session::Session;
    use ort::value::Value;
    use std::path::{Path, PathBuf};
    use std::sync::{Mutex, OnceLock, PoisonError};
    use tokenizers::{Tokenizer, TruncationParams};

    struct ModelSpec {
        dir: PathBuf,
        model_id: String,
        max_length: usize,
    }

    struct LoadedModel {
        tokenizer: Tokenizer,
        session: Mutex<Session>,
    }

    static SPEC: OnceLock<Option<ModelSpec>> = OnceLock::new();
    static LOADED: OnceLock<Option<LoadedModel>> = OnceLock::new();
    static SIGN_NAMES: OnceLock<Vec<String>> = OnceLock::new();

    fn parse_env_dir(raw: Option<String>, default_dir: Option<PathBuf>) -> Option<PathBuf> {
        let dir = match raw {
            Some(val) => {
                let trimmed = val.trim();
                if trimmed.is_empty()
                    || trimmed.eq_ignore_ascii_case("0")
                    || trimmed.eq_ignore_ascii_case("off")
                    || trimmed.eq_ignore_ascii_case("false")
                    || trimmed.eq_ignore_ascii_case("none")
                {
                    return None;
                }
                PathBuf::from(trimmed)
            }
            None => default_dir?,
        };
        (dir.join(MODEL_FILE).is_file() && dir.join(TOKENIZER_FILE).is_file()).then_some(dir)
    }

    fn read_spec(dir: PathBuf) -> Option<ModelSpec> {
        let manifest_path = dir.join(MANIFEST_FILE);
        let parsed = std::fs::read_to_string(&manifest_path)
            .ok()
            .and_then(|raw| serde_json::from_str::<serde_json::Value>(&raw).ok());
        let max_length = parsed
            .as_ref()
            .and_then(|v| v.get("max_length"))
            .and_then(serde_json::Value::as_u64)
            .and_then(|n| usize::try_from(n).ok())
            .filter(|&n| (32..=4096).contains(&n))
            .unwrap_or(DEFAULT_MAX_LENGTH);
        let model_id = parsed
            .as_ref()
            .and_then(|v| v.get("model_id"))
            .and_then(serde_json::Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .map_or_else(
                || fallback_model_id(&dir.join(MODEL_FILE)),
                ToOwned::to_owned,
            );
        Some(ModelSpec {
            dir,
            model_id,
            max_length,
        })
    }

    fn fallback_model_id(model_path: &Path) -> String {
        let meta = std::fs::metadata(model_path).ok();
        let len = meta.as_ref().map_or(0, std::fs::Metadata::len);
        let mtime = meta
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_secs());
        format!("local-onnx-{len}-{mtime}")
    }

    fn spec() -> Option<&'static ModelSpec> {
        SPEC.get_or_init(|| {
            let env_val = std::env::var(MODEL_ENV).ok();
            let default_dir = if cfg!(test) {
                None
            } else {
                Some(mxr_config::data_dir().join("models").join(MODEL_SUBDIR))
            };
            let dir = parse_env_dir(env_val, default_dir)?;
            read_spec(dir)
        })
        .as_ref()
    }

    fn load_model(spec: &ModelSpec) -> Result<LoadedModel, String> {
        let mut tokenizer = Tokenizer::from_file(spec.dir.join(TOKENIZER_FILE))
            .map_err(|e| format!("tokenizer load failed: {e}"))?;
        tokenizer
            .with_truncation(Some(TruncationParams {
                max_length: spec.max_length,
                ..Default::default()
            }))
            .map_err(|e| format!("tokenizer truncation failed: {e}"))?;
        let env = ort::init()
            .build()
            .map_err(|e| format!("ort environment init failed: {e}"))?;
        let threads = std::thread::available_parallelism()
            .map_or(4, std::num::NonZeroUsize::get)
            .clamp(1, 4);
        let session = Session::builder(&env)
            .map_err(|e| format!("ort builder failed: {e}"))?
            .with_optimization_level(GraphOptimizationLevel::Level3)
            .map_err(|e| format!("ort optimization level failed: {e}"))?
            .with_intra_threads(threads)
            .map_err(|e| format!("ort intra threads failed: {e}"))?
            .with_inter_threads(1)
            .map_err(|e| format!("ort inter threads failed: {e}"))?
            .commit_from_file(spec.dir.join(MODEL_FILE))
            .map_err(|e| format!("ort model load failed: {e}"))?;
        tracing::info!(
            model_id = spec.model_id,
            path = %spec.dir.display(),
            "loaded local neural mode classifier"
        );
        Ok(LoadedModel {
            tokenizer,
            session: Mutex::new(session),
        })
    }

    fn loaded() -> Option<&'static LoadedModel> {
        let spec = spec()?;
        LOADED
            .get_or_init(|| match load_model(spec) {
                Ok(model) => Some(model),
                Err(error) => {
                    tracing::warn!(%error, path = %spec.dir.display(), "skipping local neural mode classifier");
                    None
                }
            })
            .as_ref()
    }

    pub(super) fn active_model_id() -> Option<&'static str> {
        spec().map(|s| s.model_id.as_str())
    }

    pub(super) fn refine(email: &Email<'_>, you: &Relationship) -> Option<NeuralDecision> {
        let model = loaded()?;
        let names = SIGN_NAMES.get_or_init(mail_judge::training::sign_names);
        let counts = mail_judge::training::sign_counts(email, you);
        let mut active: Vec<&str> = names
            .iter()
            .zip(counts)
            .filter_map(|(name, count)| (count > 0).then_some(name.as_str()))
            .collect();
        active.sort_unstable();
        let prompt = format_prompt(&active, email);
        let encoding = model.tokenizer.encode(prompt, true).ok()?;
        let seq_len = encoding.len();
        if seq_len == 0 {
            return None;
        }
        let ids: Vec<i64> = encoding.get_ids().iter().map(|&id| i64::from(id)).collect();
        let mask: Vec<i64> = encoding
            .get_attention_mask()
            .iter()
            .map(|&m| i64::from(m))
            .collect();
        let input_ids = Value::from_array(([1usize, seq_len], ids)).ok()?;
        let attention_mask = Value::from_array(([1usize, seq_len], mask)).ok()?;
        let inputs = ort::inputs![
            "input_ids" => input_ids,
            "attention_mask" => attention_mask,
        ];
        let mut session = model.session.lock().unwrap_or_else(PoisonError::into_inner);
        let outputs = session.run(inputs).ok()?;
        let (_, logits) = outputs.get("logits")?.try_extract_tensor::<f32>().ok()?;
        if logits.len() < 3 {
            return None;
        }
        let barred = mail_judge::training::is_barred(email, you);
        Some(decide_from_logits(
            [logits[0], logits[1], logits[2]],
            barred,
        ))
    }

    #[cfg(test)]
    pub(super) fn resolve_dir_for_test(
        raw: Option<String>,
        default_dir: Option<PathBuf>,
    ) -> Option<PathBuf> {
        parse_env_dir(raw, default_dir)
    }
}

#[cfg(feature = "local")]
pub(super) fn active_model_id() -> Option<&'static str> {
    runtime::active_model_id()
}

#[cfg(not(feature = "local"))]
pub(super) fn active_model_id() -> Option<&'static str> {
    None
}

#[cfg(feature = "local")]
pub(super) fn refine(email: &Email<'_>, you: &Relationship) -> Option<NeuralDecision> {
    runtime::refine(email, you)
}

#[cfg(not(feature = "local"))]
pub(super) fn refine(_email: &Email<'_>, _you: &Relationship) -> Option<NeuralDecision> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use mail_judge::Text;

    #[test]
    fn cost_matrix_respects_messages_barrier_and_confidence() {
        let personal = decide_from_logits([4.0, -1.0, -2.0], false);
        assert_eq!(personal.pile, Pile::Messages);
        assert!(personal.sure);
        assert_eq!(personal.second, None);

        let barred = decide_from_logits([8.0, 1.0, -2.0], true);
        assert_eq!(barred.pile, Pile::Notices);
        assert_ne!(barred.second, Some(Pile::Messages));

        let split = decide_from_logits([0.0, 1.2, 0.9], true);
        assert_eq!(split.pile, Pile::Notices);
        assert!(!split.sure);
        assert_eq!(split.second, Some(Pile::Newsletters));
    }

    #[test]
    fn prompt_formatting_truncates_utf8_safely() {
        let body = "é".repeat(2500);
        let text = Text::plain(&body);
        let email = Email {
            from_name: "Alice",
            from_address: "alice@example.com",
            subject: "Quick note",
            text: &text,
            ..Email::default()
        };
        let rendered = format_prompt(&["DirectAddressed", "PersonalClient"], &email);
        assert!(rendered.starts_with(
            "signs: DirectAddressed PersonalClient\nfrom: Alice <alice@example.com>\nsubject: Quick note\n"
        ));
        let body_part = rendered.split('\n').nth(3).unwrap();
        assert_eq!(body_part.chars().count(), BODY_CHAR_LIMIT);
    }

    #[cfg(feature = "local")]
    #[test]
    fn model_directory_resolution_honors_disable_tokens_and_required_files() {
        let tmp = tempfile::tempdir().unwrap();
        assert_eq!(
            runtime::resolve_dir_for_test(None, Some(tmp.path().to_path_buf())),
            None
        );
        std::fs::write(tmp.path().join(MODEL_FILE), b"").unwrap();
        std::fs::write(tmp.path().join(TOKENIZER_FILE), b"").unwrap();
        assert_eq!(
            runtime::resolve_dir_for_test(None, Some(tmp.path().to_path_buf())),
            Some(tmp.path().to_path_buf())
        );
        for off in ["", "0", "off", "FALSE", "none"] {
            assert_eq!(
                runtime::resolve_dir_for_test(Some(off.into()), Some(tmp.path().to_path_buf())),
                None
            );
        }
    }

    #[cfg(feature = "local")]
    #[test]
    #[ignore = "requires a local ONNX model pointed to by MXR_MODE_NEURAL_MODEL"]
    fn local_onnx_model_classifies_uncertain_emails() {
        assert!(active_model_id().is_some());
        let personal_text = Text::plain("Hey, are we still on for 7pm near the station?");
        let personal = Email {
            from_name: "Alice",
            from_address: "alice@example.com",
            subject: "Dinner tomorrow?",
            text: &personal_text,
            ..Email::default()
        };
        let out = refine(&personal, &Relationship::default()).unwrap();
        assert_eq!(out.pile, Pile::Messages);

        let digest_text =
            Text::plain("Read our top ten engineering essays this week. Manage preferences.");
        let digest = Email {
            from_name: "Systems Weekly",
            from_address: "digest@systems.example.com",
            subject: "Issue 42: Systems engineering",
            text: &digest_text,
            ..Email::default()
        };
        let out = refine(&digest, &Relationship::default()).unwrap();
        assert_eq!(out.pile, Pile::Newsletters);

        let invoice_text = Text::plain("Your payment of $49.00 was received on 15 Dec.");
        let invoice = Email {
            from_name: "Acme Billing",
            from_address: "billing@acme.example.com",
            subject: "Invoice #4821 paid",
            text: &invoice_text,
            ..Email::default()
        };
        let out = refine(&invoice, &Relationship::default()).unwrap();
        assert_eq!(out.pile, Pile::Notices);
    }
}
