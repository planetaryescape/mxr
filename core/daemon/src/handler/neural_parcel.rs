use mxr_deliveries::DeliveryStatus;

#[cfg(any(feature = "local", test))]
const BODY_CHAR_LIMIT: usize = 2000;
#[cfg(any(feature = "local", test))]
const DEFAULT_PARCEL_THRESHOLD: f32 = 0.70;
#[cfg(any(feature = "local", test))]
const NEURAL_IDLE_TTL: std::time::Duration = std::time::Duration::from_secs(120);
#[cfg(any(feature = "local", test))]
const NEURAL_RETRY_BASE: std::time::Duration = std::time::Duration::from_secs(60);
#[cfg(any(feature = "local", test))]
const NEURAL_RETRY_MAX: std::time::Duration = std::time::Duration::from_secs(1800);
#[cfg(feature = "local")]
const DEFAULT_MAX_LENGTH: usize = 512;
#[cfg(feature = "local")]
const MAX_INTRA_THREADS: usize = 2;
#[cfg(feature = "local")]
const MODEL_ENV: &str = "MXR_PARCEL_NEURAL_MODEL";
#[cfg(feature = "local")]
const MODEL_SUBDIR: &str = "parcel-classifier";
#[cfg(feature = "local")]
const MODEL_FILE: &str = "model.onnx";
#[cfg(feature = "local")]
const TOKENIZER_FILE: &str = "tokenizer.json";
#[cfg(feature = "local")]
const MANIFEST_FILE: &str = "manifest.json";

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct NeuralParcelDecision {
    pub is_parcel: bool,
    pub parcel_prob: f32,
    pub stage: DeliveryStatus,
    pub stage_prob: f32,
}

#[cfg(any(feature = "local", test))]
fn status_at(index: usize) -> DeliveryStatus {
    match index {
        0 => DeliveryStatus::Ordered,
        1 => DeliveryStatus::InfoReceived,
        2 => DeliveryStatus::InTransit,
        3 => DeliveryStatus::OutForDelivery,
        4 => DeliveryStatus::AttemptFail,
        5 => DeliveryStatus::AvailableForPickup,
        6 => DeliveryStatus::Delivered,
        7 => DeliveryStatus::Exception,
        8 => DeliveryStatus::Returned,
        _ => DeliveryStatus::Cancelled,
    }
}

#[cfg(any(feature = "local", test))]
fn softmax<const N: usize>(logits: [f32; N], temp: f32) -> [f32; N] {
    let t = temp.clamp(0.1, 10.0);
    let scaled = logits.map(|z| z / t);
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
    kind_logits: [f32; 5],
    stage_logits: [f32; 10],
    kind_temp: f32,
    stage_temp: f32,
    parcel_threshold: f32,
) -> NeuralParcelDecision {
    let kind_probs = softmax(kind_logits, kind_temp);
    let parcel_prob = kind_probs[0];
    let stage_probs = softmax(stage_logits, stage_temp);
    let (best_stage, stage_prob) = stage_probs
        .iter()
        .copied()
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .unwrap_or((2, 0.0));
    NeuralParcelDecision {
        is_parcel: parcel_prob >= parcel_threshold,
        parcel_prob,
        stage: status_at(best_stage),
        stage_prob,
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
fn format_prompt(
    from_name: &str,
    from_email: &str,
    subject: &str,
    body: &str,
    links: &[&str],
    attachments: &[&str],
) -> String {
    let body = truncate_chars(body.trim(), BODY_CHAR_LIMIT);
    let atts = if attachments.is_empty() {
        "none".to_string()
    } else {
        attachments.join(", ")
    };
    let link_str = if links.is_empty() {
        "none".to_string()
    } else {
        links
            .iter()
            .take(5)
            .map(|l| truncate_chars(l, 120))
            .collect::<Vec<_>>()
            .join(" ")
    };
    format!(
        "from: {} <{}>\nattachments: {}\nlinks: {}\nsubject: {}\n{}",
        from_name.trim(),
        from_email.trim(),
        atts,
        link_str,
        subject.trim(),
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
struct NeuralParcelCache<T> {
    state: CacheState<T>,
}

#[cfg(any(feature = "local", test))]
impl<T> NeuralParcelCache<T> {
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
}

#[cfg(feature = "local")]
mod runtime {
    use super::*;
    use ort::environment::Environment;
    use ort::session::builder::GraphOptimizationLevel;
    use ort::session::Session;
    use ort::value::Value;
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex, OnceLock, PoisonError};
    use std::time::Instant;
    use tokenizers::{Tokenizer, TruncationParams};

    struct ModelSpec {
        dir: PathBuf,
        max_length: usize,
        kind_temp: f32,
        stage_temp: f32,
        parcel_threshold: f32,
    }

    struct LoadedModel {
        tokenizer: Tokenizer,
        session: Mutex<Session>,
        kind_temp: f32,
        stage_temp: f32,
        parcel_threshold: f32,
    }

    static SPEC: OnceLock<Option<ModelSpec>> = OnceLock::new();
    static ORT_ENV: OnceLock<Result<Environment, String>> = OnceLock::new();
    static CACHE: Mutex<NeuralParcelCache<LoadedModel>> = Mutex::new(NeuralParcelCache::new());
    static LOAD_GATE: Mutex<()> = Mutex::new(());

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
        let parsed = std::fs::read_to_string(dir.join(MANIFEST_FILE))
            .ok()
            .and_then(|raw| serde_json::from_str::<serde_json::Value>(&raw).ok());
        let max_length = parsed
            .as_ref()
            .and_then(|v| v.get("max_length"))
            .and_then(serde_json::Value::as_u64)
            .and_then(|n| usize::try_from(n).ok())
            .filter(|&n| (32..=4096).contains(&n))
            .unwrap_or(DEFAULT_MAX_LENGTH);
        let float_field = |key: &str, default: f32| {
            parsed
                .as_ref()
                .and_then(|v| v.get(key))
                .and_then(serde_json::Value::as_f64)
                .map(|n| n as f32)
                .filter(|n| n.is_finite())
                .unwrap_or(default)
        };
        Some(ModelSpec {
            dir,
            max_length,
            kind_temp: float_field("kind_temperature", 1.0),
            stage_temp: float_field("stage_temperature", 1.0),
            parcel_threshold: float_field("parcel_threshold", DEFAULT_PARCEL_THRESHOLD),
        })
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
        Ok(LoadedModel {
            tokenizer,
            session: Mutex::new(session),
            kind_temp: spec.kind_temp,
            stage_temp: spec.stage_temp,
            parcel_threshold: spec.parcel_threshold,
        })
    }

    fn loaded() -> Option<Arc<LoadedModel>> {
        let spec = spec()?;
        let initial = CACHE
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(Instant::now());
        match initial {
            CacheLookup::Hit(model) => return Some(model),
            CacheLookup::Backoff => return None,
            CacheLookup::Miss => {}
        }
        let _gate = LOAD_GATE.lock().unwrap_or_else(PoisonError::into_inner);
        let rechecked = CACHE
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(Instant::now());
        match rechecked {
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
                    "skipping local neural parcel classifier"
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
            tracing::info!("evicted idle local neural parcel classifier");
        }
    }

    pub(super) fn refine(
        from_name: &str,
        from_email: &str,
        subject: &str,
        body: &str,
        links: &[&str],
        attachments: &[&str],
    ) -> Option<NeuralParcelDecision> {
        let model = loaded()?;
        let prompt = format_prompt(from_name, from_email, subject, body, links, attachments);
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
        let (_, kind_slice) = outputs
            .get("kind_logits")?
            .try_extract_tensor::<f32>()
            .ok()?;
        let (_, stage_slice) = outputs
            .get("stage_logits")?
            .try_extract_tensor::<f32>()
            .ok()?;
        if kind_slice.len() < 5 || stage_slice.len() < 10 {
            return None;
        }
        let kind_logits: [f32; 5] = kind_slice[..5].try_into().ok()?;
        let stage_logits: [f32; 10] = stage_slice[..10].try_into().ok()?;
        let decision = decide_from_logits(
            kind_logits,
            stage_logits,
            model.kind_temp,
            model.stage_temp,
            model.parcel_threshold,
        );
        drop(outputs);
        drop(session);
        CACHE
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .touch(Instant::now());
        Some(decision)
    }
}

#[cfg(feature = "local")]
pub(super) async fn refine(
    from_name: &str,
    from_email: &str,
    subject: &str,
    body: &str,
    links: &[&str],
    attachments: &[&str],
) -> Option<NeuralParcelDecision> {
    let from_name = from_name.to_string();
    let from_email = from_email.to_string();
    let subject = subject.to_string();
    let body = body.to_string();
    let links: Vec<String> = links.iter().map(|s| (*s).to_string()).collect();
    let attachments: Vec<String> = attachments.iter().map(|s| (*s).to_string()).collect();
    tokio::task::spawn_blocking(move || {
        let link_refs: Vec<&str> = links.iter().map(String::as_str).collect();
        let att_refs: Vec<&str> = attachments.iter().map(String::as_str).collect();
        runtime::refine(
            &from_name,
            &from_email,
            &subject,
            &body,
            &link_refs,
            &att_refs,
        )
    })
    .await
    .ok()
    .flatten()
}

#[cfg(not(feature = "local"))]
pub(super) async fn refine(
    _from_name: &str,
    _from_email: &str,
    _subject: &str,
    _body: &str,
    _links: &[&str],
    _attachments: &[&str],
) -> Option<NeuralParcelDecision> {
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

    #[test]
    fn multi_head_logits_select_parcel_threshold_and_stage() {
        let parcel = decide_from_logits(
            [3.5, -1.0, -1.0, -1.0, -2.0],
            [-1.0, 4.0, 0.5, -1.0, -2.0, -2.0, -1.0, -2.0, -2.0, -2.0],
            1.0,
            1.0,
            DEFAULT_PARCEL_THRESHOLD,
        );
        assert!(parcel.is_parcel);
        assert_eq!(parcel.stage, DeliveryStatus::InfoReceived);
        assert!(parcel.parcel_prob > 0.9);
        assert!(parcel.stage_prob > 0.9);

        let non_parcel = decide_from_logits(
            [-1.0, 2.5, -1.0, -1.0, 1.0],
            [0.0; 10],
            1.0,
            1.0,
            DEFAULT_PARCEL_THRESHOLD,
        );
        assert!(!non_parcel.is_parcel);
    }

    #[test]
    fn prompt_formatting_truncates_utf8_and_includes_links_and_attachments() {
        let body = "é".repeat(2500);
        let rendered = format_prompt(
            "DPD",
            "yourorder@dpd.co.uk",
            "We're expecting your parcel",
            &body,
            &["https://www.dpd.co.uk/d/abc123"],
            &["dispatch.pdf"],
        );
        assert!(rendered.contains("attachments: dispatch.pdf"));
        assert!(rendered.contains("links: https://www.dpd.co.uk/d/abc123"));
        let body_part = rendered.split('\n').nth(4).unwrap();
        assert_eq!(body_part.chars().count(), BODY_CHAR_LIMIT);
    }

    #[test]
    fn idle_eviction_and_backoff_behave_cleanly() {
        let mut cache = NeuralParcelCache::<u32>::new();
        let t0 = std::time::Instant::now();
        assert!(matches!(cache.get(t0), CacheLookup::Miss));
        cache.insert_loaded(std::sync::Arc::new(1), t0);
        assert!(matches!(cache.get(t0), CacheLookup::Hit(v) if *v == 1));
        let t_touch = t0 + std::time::Duration::from_secs(60);
        cache.touch(t_touch);
        assert!(cache
            .evict_if_idle(t_touch + NEURAL_IDLE_TTL - std::time::Duration::from_secs(1))
            .is_none());
        assert!(cache.evict_if_idle(t_touch + NEURAL_IDLE_TTL).is_some());
        let retry = cache.mark_failed(t0);
        assert_eq!(retry, NEURAL_RETRY_BASE);
        assert!(matches!(
            cache.get(t0 + retry - std::time::Duration::from_secs(1)),
            CacheLookup::Backoff
        ));
        assert!(matches!(cache.get(t0 + retry), CacheLookup::Miss));
    }
}
