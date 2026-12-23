use mail_events::{Email, EventKind, EventStage};

#[cfg(any(feature = "local", test))]
const KIND_CLASSES: usize = 5;
#[cfg(any(feature = "local", test))]
const STAGE_CLASSES: usize = 7;
#[cfg(any(feature = "local", test))]
const EVENT_THRESHOLD: f32 = 0.55;
#[cfg(any(feature = "local", test))]
const SURE_THRESHOLD: f32 = 0.80;
#[cfg(any(feature = "local", test))]
const BODY_CHAR_LIMIT: usize = 2000;
#[cfg(feature = "local")]
const NEURAL_IDLE_TTL: std::time::Duration = std::time::Duration::from_secs(120);
#[cfg(feature = "local")]
const NEURAL_RETRY_BASE: std::time::Duration = std::time::Duration::from_secs(60);
#[cfg(feature = "local")]
const NEURAL_RETRY_MAX: std::time::Duration = std::time::Duration::from_secs(1800);
#[cfg(feature = "local")]
const DEFAULT_MAX_LENGTH: usize = 512;
#[cfg(feature = "local")]
const MAX_INTRA_THREADS: usize = 2;
#[cfg(feature = "local")]
const MODEL_ENV: &str = "MXR_CALENDAR_NEURAL_MODEL";
#[cfg(feature = "local")]
const MODEL_SUBDIR: &str = "calendar-classifier";
#[cfg(feature = "local")]
const MODEL_FILE: &str = "model.onnx";
#[cfg(feature = "local")]
const TOKENIZER_FILE: &str = "tokenizer.json";
#[cfg(feature = "local")]
const MANIFEST_FILE: &str = "manifest.json";

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct NeuralCalendarDecision {
    pub kind: EventKind,
    pub stage: Option<EventStage>,
    pub confidence: f32,
    pub sure: bool,
}

#[cfg(any(feature = "local", test))]
fn kind_at(index: usize) -> EventKind {
    match index {
        0 => EventKind::Meeting,
        1 => EventKind::Appointment,
        2 => EventKind::Reservation,
        3 => EventKind::TicketOrSocial,
        _ => EventKind::None,
    }
}

#[cfg(any(feature = "local", test))]
fn stage_at(index: usize) -> EventStage {
    match index {
        0 => EventStage::Proposed,
        1 => EventStage::Invited,
        2 => EventStage::Confirmed,
        3 => EventStage::Updated,
        4 => EventStage::Cancelled,
        5 => EventStage::Reminder,
        _ => EventStage::RsvpReply,
    }
}

#[cfg(any(feature = "local", test))]
fn softmax<const N: usize>(logits: [f32; N], temperature: f32) -> [f32; N] {
    let temp = if temperature.is_finite() && temperature > 0.05 {
        temperature
    } else {
        1.0
    };
    let scaled = logits.map(|z| z / temp);
    let max = scaled.into_iter().fold(f32::NEG_INFINITY, f32::max);
    let exp = scaled.map(|z| (z - max).exp());
    let sum: f32 = exp.into_iter().sum();
    if sum <= 0.0 || !sum.is_finite() {
        return [1.0 / (N as f32); N];
    }
    exp.map(|e| e / sum)
}

#[cfg(any(feature = "local", test))]
pub(super) fn decide_from_logits(
    kind_logits: [f32; KIND_CLASSES],
    stage_logits: [f32; STAGE_CLASSES],
    kind_temp: f32,
    stage_temp: f32,
    event_threshold: f32,
) -> NeuralCalendarDecision {
    let kind_probs = softmax(kind_logits, kind_temp);
    let none_prob = kind_probs[4];
    let event_prob = (1.0 - none_prob).clamp(0.0, 1.0);

    if event_prob < event_threshold {
        return NeuralCalendarDecision {
            kind: EventKind::None,
            stage: None,
            confidence: none_prob,
            sure: none_prob >= SURE_THRESHOLD,
        };
    }

    let best_kind = (0..4)
        .max_by(|a, b| kind_probs[*a].total_cmp(&kind_probs[*b]))
        .unwrap_or(0);
    let stage_probs = softmax(stage_logits, stage_temp);
    let best_stage = (0..STAGE_CLASSES)
        .max_by(|a, b| stage_probs[*a].total_cmp(&stage_probs[*b]))
        .unwrap_or(2);
    let confidence = kind_probs[best_kind].max(event_prob);
    NeuralCalendarDecision {
        kind: kind_at(best_kind),
        stage: Some(stage_at(best_stage)),
        confidence,
        sure: confidence >= SURE_THRESHOLD && stage_probs[best_stage] >= 0.65,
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
pub(super) fn format_prompt(signs: &[&str], email: &Email<'_>, attachments: &[&str]) -> String {
    let body = email
        .texts
        .first()
        .map_or("", |t| truncate_chars(t.trim(), BODY_CHAR_LIMIT));
    let links = email
        .links
        .iter()
        .take(5)
        .map(|l| truncate_chars(l, 120))
        .collect::<Vec<_>>()
        .join(" ");
    let atts = if attachments.is_empty() {
        "none".to_string()
    } else {
        attachments.join(", ")
    };
    format!(
        "signs: {}\nfrom: {}\nattachments: {}\nlinks: {}\nsubject: {}\n{}",
        if signs.is_empty() {
            "none".to_string()
        } else {
            signs.join(" ")
        },
        email.sender.trim(),
        atts,
        if links.is_empty() { "none" } else { &links },
        email.subject.trim(),
        body,
    )
}

#[cfg(feature = "local")]
mod runtime {
    use super::{
        decide_from_logits, format_prompt, NeuralCalendarDecision, DEFAULT_MAX_LENGTH,
        EVENT_THRESHOLD, KIND_CLASSES, MANIFEST_FILE, MAX_INTRA_THREADS, MODEL_ENV, MODEL_FILE,
        MODEL_SUBDIR, NEURAL_IDLE_TTL, NEURAL_RETRY_BASE, NEURAL_RETRY_MAX, STAGE_CLASSES,
        TOKENIZER_FILE,
    };
    use mail_events::Email;
    use ort::environment::Environment;
    use ort::session::builder::GraphOptimizationLevel;
    use ort::session::Session;
    use ort::value::Tensor;
    use serde::Deserialize;
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Mutex, OnceLock};
    use std::time::Instant;
    use tokenizers::Tokenizer;

    #[derive(Deserialize)]
    struct Manifest {
        #[serde(default = "default_max_length")]
        max_length: usize,
        #[serde(default = "default_temp")]
        kind_temp: f32,
        #[serde(default = "default_temp")]
        stage_temp: f32,
        #[serde(default = "default_threshold")]
        event_threshold: f32,
    }

    const fn default_max_length() -> usize {
        DEFAULT_MAX_LENGTH
    }

    const fn default_temp() -> f32 {
        1.0
    }

    const fn default_threshold() -> f32 {
        EVENT_THRESHOLD
    }

    struct LoadedModel {
        session: Mutex<Session>,
        tokenizer: Tokenizer,
        max_length: usize,
        kind_temp: f32,
        stage_temp: f32,
        event_threshold: f32,
    }

    enum CacheState {
        Unloaded,
        Loaded {
            model: Arc<LoadedModel>,
            last_accessed: Instant,
        },
        Failed {
            retry_at: Instant,
            attempts: u32,
        },
    }

    struct ModelCache {
        state: CacheState,
    }

    impl ModelCache {
        const fn new() -> Self {
            Self {
                state: CacheState::Unloaded,
            }
        }
    }

    static CACHE: OnceLock<Mutex<ModelCache>> = OnceLock::new();
    static ORT_ENV: OnceLock<Result<Environment, String>> = OnceLock::new();

    fn cache() -> &'static Mutex<ModelCache> {
        CACHE.get_or_init(|| Mutex::new(ModelCache::new()))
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

    fn model_dir() -> Option<PathBuf> {
        if let Ok(env_path) = std::env::var(MODEL_ENV) {
            let p = PathBuf::from(env_path);
            if p.join(MODEL_FILE).is_file() && p.join(TOKENIZER_FILE).is_file() {
                return Some(p);
            }
            return None;
        }
        let base = dirs::data_local_dir()?
            .join("mxr")
            .join("models")
            .join(MODEL_SUBDIR);
        if base.join(MODEL_FILE).is_file() && base.join(TOKENIZER_FILE).is_file() {
            Some(base)
        } else {
            None
        }
    }

    fn load_model(dir: &Path) -> Option<LoadedModel> {
        let manifest: Manifest = std::fs::read_to_string(dir.join(MANIFEST_FILE))
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or(Manifest {
                max_length: DEFAULT_MAX_LENGTH,
                kind_temp: 1.0,
                stage_temp: 1.0,
                event_threshold: EVENT_THRESHOLD,
            });
        if !tokenizers::utils::parallelism::is_parallelism_configured() {
            tokenizers::utils::parallelism::set_parallelism(false);
        }
        let tokenizer = Tokenizer::from_file(dir.join(TOKENIZER_FILE)).ok()?;
        let env = ort_env().ok()?;
        let session = Session::builder(env)
            .ok()?
            .with_optimization_level(GraphOptimizationLevel::Level3)
            .ok()?
            .with_intra_threads(MAX_INTRA_THREADS)
            .ok()?
            .with_inter_threads(1)
            .ok()?
            .with_parallel_execution(false)
            .ok()?
            .commit_from_file(dir.join(MODEL_FILE))
            .ok()?;
        Some(LoadedModel {
            session: Mutex::new(session),
            tokenizer,
            max_length: manifest.max_length.clamp(64, 1024),
            kind_temp: manifest.kind_temp,
            stage_temp: manifest.stage_temp,
            event_threshold: manifest.event_threshold,
        })
    }

    pub(super) fn evict_if_idle() {
        let now = Instant::now();
        if let Ok(mut guard) = cache().lock() {
            if let CacheState::Loaded { last_accessed, .. } = guard.state {
                if now.saturating_duration_since(last_accessed) >= NEURAL_IDLE_TTL {
                    guard.state = CacheState::Unloaded;
                }
            }
        }
    }

    pub(super) fn refine(
        signs: &[&str],
        email: &Email<'_>,
        attachments: &[&str],
    ) -> Option<NeuralCalendarDecision> {
        let now = Instant::now();
        let model = {
            let mut guard = cache().lock().ok()?;
            match &mut guard.state {
                CacheState::Loaded {
                    model,
                    last_accessed,
                } => {
                    *last_accessed = now;
                    Arc::clone(model)
                }
                CacheState::Failed { retry_at, .. } if now < *retry_at => return None,
                _ => {
                    let dir = model_dir()?;
                    match load_model(&dir) {
                        Some(loaded) => {
                            let arc = Arc::new(loaded);
                            guard.state = CacheState::Loaded {
                                model: Arc::clone(&arc),
                                last_accessed: now,
                            };
                            arc
                        }
                        None => {
                            let attempts = match guard.state {
                                CacheState::Failed { attempts, .. } => attempts.saturating_add(1),
                                _ => 1,
                            };
                            let shift = attempts.saturating_sub(1).min(5);
                            let delay = NEURAL_RETRY_BASE
                                .checked_mul(1u32 << shift)
                                .map_or(NEURAL_RETRY_MAX, |d| d.min(NEURAL_RETRY_MAX));
                            guard.state = CacheState::Failed {
                                retry_at: now + delay,
                                attempts,
                            };
                            return None;
                        }
                    }
                }
            }
        };

        let prompt = format_prompt(signs, email, attachments);
        let encoding = model.tokenizer.encode(prompt, true).ok()?;
        let len = encoding.get_ids().len().min(model.max_length);
        if len == 0 {
            return None;
        }
        let ids: Vec<i64> = encoding.get_ids()[..len]
            .iter()
            .map(|&v| i64::from(v))
            .collect();
        let mask: Vec<i64> = encoding.get_attention_mask()[..len]
            .iter()
            .map(|&v| i64::from(v))
            .collect();

        let ids_tensor = Tensor::from_array(([1usize, len], ids)).ok()?;
        let mask_tensor = Tensor::from_array(([1usize, len], mask)).ok()?;

        let mut session = model.session.lock().ok()?;
        let outputs = session
            .run(ort::inputs![
                "input_ids" => ids_tensor,
                "attention_mask" => mask_tensor,
            ])
            .ok()?;

        let (_, kind_slice) = outputs
            .get("kind_logits")?
            .try_extract_tensor::<f32>()
            .ok()?;
        let (_, stage_slice) = outputs
            .get("stage_logits")?
            .try_extract_tensor::<f32>()
            .ok()?;
        if kind_slice.len() < KIND_CLASSES || stage_slice.len() < STAGE_CLASSES {
            return None;
        }

        let mut kind_logits = [0.0f32; KIND_CLASSES];
        kind_logits.copy_from_slice(&kind_slice[..KIND_CLASSES]);
        let mut stage_logits = [0.0f32; STAGE_CLASSES];
        stage_logits.copy_from_slice(&stage_slice[..STAGE_CLASSES]);

        Some(decide_from_logits(
            kind_logits,
            stage_logits,
            model.kind_temp,
            model.stage_temp,
            model.event_threshold,
        ))
    }
}

#[cfg(feature = "local")]
pub(super) fn refine(
    signs: &[&str],
    email: &Email<'_>,
    attachments: &[&str],
) -> Option<NeuralCalendarDecision> {
    runtime::refine(signs, email, attachments)
}

#[cfg(not(feature = "local"))]
pub(super) fn refine(
    _signs: &[&str],
    _email: &Email<'_>,
    _attachments: &[&str],
) -> Option<NeuralCalendarDecision> {
    None
}

#[cfg(feature = "local")]
pub(crate) fn evict_if_idle() {
    runtime::evict_if_idle();
}

#[cfg(not(feature = "local"))]
pub(crate) fn evict_if_idle() {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decides_event_kind_and_stage_from_multi_head_logits() {
        let decision = decide_from_logits(
            [0.2, 3.4, -0.5, -1.0, -2.5],
            [-1.0, -0.5, 2.8, 0.1, -0.8, 0.4, -1.2],
            1.0,
            1.0,
            EVENT_THRESHOLD,
        );
        assert_eq!(decision.kind, EventKind::Appointment);
        assert_eq!(decision.stage, Some(EventStage::Confirmed));
        assert!(decision.sure);
    }

    #[test]
    fn suppresses_non_events_when_none_probability_is_high() {
        let decision = decide_from_logits(
            [-1.0, -1.2, -1.5, -0.8, 3.5],
            [0.0; STAGE_CLASSES],
            1.0,
            1.0,
            EVENT_THRESHOLD,
        );
        assert_eq!(decision.kind, EventKind::None);
        assert_eq!(decision.stage, None);
        assert!(decision.sure);
    }

    #[test]
    fn formats_prompt_with_signs_and_attachments() {
        let email = Email {
            sender: "Clinic <booking@clinic.example>",
            subject: "Appointment confirmed",
            texts: &["Your appointment is on Tuesday at 10:00."],
            links: &["https://clinic.example/manage/1"],
            ..Default::default()
        };
        let prompt = format_prompt(&["appointment_cue"], &email, &["appointment.ics"]);
        assert!(prompt.contains("signs: appointment_cue"));
        assert!(prompt.contains("attachments: appointment.ics"));
        assert!(prompt.contains("subject: Appointment confirmed"));
    }
}
