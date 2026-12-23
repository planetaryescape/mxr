use mail_judge::{Email, Pile, Relationship};

#[cfg(any(feature = "local", test))]
const COST: [[f32; 3]; 3] = [[0.0, 6.0, 10.0], [2.0, 0.0, 4.0], [2.0, 1.0, 0.0]];
#[cfg(any(feature = "local", test))]
const SURE: f32 = 0.80;
#[cfg(any(feature = "local", test))]
const ALSO: f32 = 0.25;
#[cfg(any(feature = "local", test))]
const BODY_CHAR_LIMIT: usize = 2000;
#[cfg(any(feature = "local", test))]
const NEURAL_IDLE_TTL: std::time::Duration = std::time::Duration::from_secs(120);
#[cfg(any(feature = "local", test))]
const NEURAL_RETRY_BASE: std::time::Duration = std::time::Duration::from_secs(60);
#[cfg(any(feature = "local", test))]
const NEURAL_RETRY_MAX: std::time::Duration = std::time::Duration::from_secs(1800);
#[cfg(feature = "local")]
const DEFAULT_MAX_LENGTH: usize = 384;
#[cfg(feature = "local")]
const MAX_INTRA_THREADS: usize = 2;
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

#[cfg(any(feature = "local", test))]
enum CacheLookup<T> {
    Hit(std::sync::Arc<T>),
    Miss,
    Backoff,
}

#[cfg(any(feature = "local", test))]
enum CacheState<T> {
    Unloaded,
    Loaded {
        model: std::sync::Arc<T>,
        last_accessed: std::time::Instant,
    },
    Failed {
        retry_at: std::time::Instant,
        attempts: u32,
    },
}

#[cfg(any(feature = "local", test))]
struct NeuralModeCache<T> {
    state: CacheState<T>,
}

#[cfg(any(feature = "local", test))]
impl<T> NeuralModeCache<T> {
    const fn new() -> Self {
        Self {
            state: CacheState::Unloaded,
        }
    }

    fn get(&mut self, now: std::time::Instant) -> CacheLookup<T> {
        match &mut self.state {
            CacheState::Loaded {
                model,
                last_accessed,
            } => {
                *last_accessed = now;
                CacheLookup::Hit(std::sync::Arc::clone(model))
            }
            CacheState::Unloaded => CacheLookup::Miss,
            CacheState::Failed { retry_at, .. } => {
                if now < *retry_at {
                    CacheLookup::Backoff
                } else {
                    CacheLookup::Miss
                }
            }
        }
    }

    fn insert_loaded(&mut self, model: std::sync::Arc<T>, now: std::time::Instant) {
        self.state = CacheState::Loaded {
            model,
            last_accessed: now,
        };
    }

    fn mark_failed(&mut self, now: std::time::Instant) -> std::time::Duration {
        let attempts = match self.state {
            CacheState::Failed { attempts, .. } => attempts.saturating_add(1),
            CacheState::Unloaded | CacheState::Loaded { .. } => 1,
        };
        let shift = attempts.saturating_sub(1).min(5);
        let delay = NEURAL_RETRY_BASE
            .checked_mul(1u32 << shift)
            .map_or(NEURAL_RETRY_MAX, |d| d.min(NEURAL_RETRY_MAX));
        self.state = CacheState::Failed {
            retry_at: now + delay,
            attempts,
        };
        delay
    }

    fn touch(&mut self, now: std::time::Instant) {
        if let CacheState::Loaded { last_accessed, .. } = &mut self.state {
            *last_accessed = now;
        }
    }

    fn evict_if_idle(&mut self, now: std::time::Instant) -> Option<std::sync::Arc<T>> {
        let idle = matches!(
            self.state,
            CacheState::Loaded { last_accessed, .. }
                if now.saturating_duration_since(last_accessed) >= NEURAL_IDLE_TTL
        );
        if !idle {
            return None;
        }
        match std::mem::replace(&mut self.state, CacheState::Unloaded) {
            CacheState::Loaded { model, .. } => Some(model),
            CacheState::Unloaded | CacheState::Failed { .. } => None,
        }
    }

    #[cfg(test)]
    const fn is_loaded(&self) -> bool {
        matches!(self.state, CacheState::Loaded { .. })
    }
}

#[cfg(feature = "local")]
mod runtime {
    use super::*;
    use ort::environment::Environment;
    use ort::session::builder::GraphOptimizationLevel;
    use ort::session::Session;
    use ort::value::Value;
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Mutex, OnceLock, PoisonError};
    use std::time::Instant;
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
    static ORT_ENV: OnceLock<Result<Environment, String>> = OnceLock::new();
    static CACHE: Mutex<NeuralModeCache<LoadedModel>> = Mutex::new(NeuralModeCache::new());
    static LOAD_GATE: Mutex<()> = Mutex::new(());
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

    fn ort_env() -> Result<&'static Environment, String> {
        ORT_ENV
            .get_or_init(|| {
                ort::init()
                    .build()
                    .map_err(|e| format!("ort environment init failed: {e}"))
            })
            .as_ref()
            .map_err(Clone::clone)
    }

    fn load_model(spec: &ModelSpec) -> Result<LoadedModel, String> {
        if !tokenizers::utils::parallelism::is_parallelism_configured() {
            tokenizers::utils::parallelism::set_parallelism(false);
        }
        let mut tokenizer = Tokenizer::from_file(spec.dir.join(TOKENIZER_FILE))
            .map_err(|e| format!("tokenizer load failed: {e}"))?;
        tokenizer
            .with_truncation(Some(TruncationParams {
                max_length: spec.max_length,
                ..Default::default()
            }))
            .map_err(|e| format!("tokenizer truncation failed: {e}"))?;
        let env = ort_env()?;
        let threads = std::thread::available_parallelism()
            .map_or(MAX_INTRA_THREADS, std::num::NonZeroUsize::get)
            .clamp(1, MAX_INTRA_THREADS);
        let session = Session::builder(env)
            .map_err(|e| format!("ort builder failed: {e}"))?
            .with_optimization_level(GraphOptimizationLevel::Level1)
            .map_err(|e| format!("ort optimization level failed: {e}"))?
            .with_intra_threads(threads)
            .map_err(|e| format!("ort intra threads failed: {e}"))?
            .with_inter_threads(1)
            .map_err(|e| format!("ort inter threads failed: {e}"))?
            .with_parallel_execution(false)
            .map_err(|e| format!("ort execution mode failed: {e}"))?
            .with_memory_pattern(false)
            .map_err(|e| format!("ort memory pattern failed: {e}"))?
            .with_intra_op_spinning(false)
            .map_err(|e| format!("ort intra spin failed: {e}"))?
            .with_inter_op_spinning(false)
            .map_err(|e| format!("ort inter spin failed: {e}"))?
            .commit_from_file(spec.dir.join(MODEL_FILE))
            .map_err(|e| format!("ort model load failed: {e}"))?;
        tracing::info!(
            model_id = spec.model_id,
            path = %spec.dir.display(),
            threads,
            "loaded local neural mode classifier"
        );
        Ok(LoadedModel {
            tokenizer,
            session: Mutex::new(session),
        })
    }

    fn loaded() -> Option<Arc<LoadedModel>> {
        let spec = spec()?;
        let lookup = CACHE
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(Instant::now());
        match lookup {
            CacheLookup::Hit(model) => return Some(model),
            CacheLookup::Backoff => return None,
            CacheLookup::Miss => {}
        }
        let _gate = LOAD_GATE.lock().unwrap_or_else(PoisonError::into_inner);
        let lookup = CACHE
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(Instant::now());
        match lookup {
            CacheLookup::Hit(model) => return Some(model),
            CacheLookup::Backoff => return None,
            CacheLookup::Miss => {}
        }
        match load_model(spec) {
            Ok(model) => {
                let model = Arc::new(model);
                CACHE
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .insert_loaded(Arc::clone(&model), Instant::now());
                Some(model)
            }
            Err(error) => {
                let retry_in = CACHE
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .mark_failed(Instant::now());
                tracing::warn!(
                    %error,
                    retry_in_secs = retry_in.as_secs(),
                    path = %spec.dir.display(),
                    "skipping local neural mode classifier"
                );
                None
            }
        }
    }

    pub(super) fn evict_idle() {
        let evicted = CACHE
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .evict_if_idle(Instant::now());
        if let Some(model) = evicted {
            drop(model);
            crate::allocator::purge_unused();
            tracing::info!("evicted idle local neural mode classifier");
        }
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
        let decision = decide_from_logits(
            [logits[0], logits[1], logits[2]],
            mail_judge::training::is_barred(email, you),
        );
        drop(outputs);
        drop(session);
        CACHE
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .touch(Instant::now());
        Some(decision)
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

#[cfg(feature = "local")]
pub(super) fn evict_idle() {
    runtime::evict_idle();
}

#[cfg(not(feature = "local"))]
pub(super) fn evict_idle() {}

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

    #[test]
    fn idle_eviction_unloads_only_after_ttl_and_ignores_unloaded_or_failed() {
        let mut cache = NeuralModeCache::<u32>::new();
        let start = std::time::Instant::now();

        assert!(cache.evict_if_idle(start).is_none());
        assert!(!cache.is_loaded());
        assert!(matches!(cache.get(start), CacheLookup::Miss));

        let model = std::sync::Arc::new(42);
        cache.insert_loaded(std::sync::Arc::clone(&model), start);
        assert!(cache.is_loaded());

        let before_ttl = start + NEURAL_IDLE_TTL - std::time::Duration::from_secs(1);
        assert!(cache.evict_if_idle(before_ttl).is_none());
        assert!(cache.is_loaded());

        let touched = start + std::time::Duration::from_secs(60);
        assert!(matches!(cache.get(touched), CacheLookup::Hit(hit) if *hit == 42));
        assert!(cache.evict_if_idle(start + NEURAL_IDLE_TTL).is_none());
        assert!(cache.is_loaded());

        let retouched = touched + std::time::Duration::from_secs(60);
        cache.touch(retouched);
        assert!(cache.evict_if_idle(touched + NEURAL_IDLE_TTL).is_none());
        assert!(cache.is_loaded());

        let expired = retouched + NEURAL_IDLE_TTL;
        let evicted = cache.evict_if_idle(expired);
        assert!(evicted.is_some());
        assert!(!cache.is_loaded());
        assert!(matches!(cache.get(expired), CacheLookup::Miss));
        assert!(cache.evict_if_idle(expired + NEURAL_IDLE_TTL).is_none());
    }

    #[test]
    fn failed_loads_back_off_exponentially_and_recover_after_success() {
        let mut cache = NeuralModeCache::<u32>::new();
        let t0 = std::time::Instant::now();

        let d1 = cache.mark_failed(t0);
        assert_eq!(d1, NEURAL_RETRY_BASE);
        assert!(cache.evict_if_idle(t0 + NEURAL_IDLE_TTL).is_none());
        assert!(matches!(
            cache.get(t0 + d1 - std::time::Duration::from_secs(1)),
            CacheLookup::Backoff
        ));
        assert!(matches!(cache.get(t0 + d1), CacheLookup::Miss));

        let t1 = t0 + d1;
        let d2 = cache.mark_failed(t1);
        assert_eq!(d2, NEURAL_RETRY_BASE * 2);
        assert!(matches!(cache.get(t1 + d1), CacheLookup::Backoff));
        assert!(matches!(cache.get(t1 + d2), CacheLookup::Miss));

        let mut t = t1 + d2;
        let mut last = d2;
        for _ in 0..8 {
            last = cache.mark_failed(t);
            t += last;
        }
        assert_eq!(last, NEURAL_RETRY_MAX);

        cache.insert_loaded(std::sync::Arc::new(7), t);
        assert!(matches!(cache.get(t), CacheLookup::Hit(hit) if *hit == 7));
        assert_eq!(cache.mark_failed(t), NEURAL_RETRY_BASE);
    }

    #[test]
    fn module_evict_idle_is_noop_when_unloaded() {
        evict_idle();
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
