use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct StylometryMetrics {
    pub formality_score: f64,
    pub avg_sentence_len: f64,
    pub sentence_count: u32,
    pub word_count: u32,
    pub emoji_rate_per_1k_chars: f64,
    pub exclamation_rate_per_msg: f64,
    pub questions_per_msg: f64,
    pub contraction_rate: f64,
    pub lowercase_opener_rate: f64,
    pub top_openers: Vec<String>,
    pub top_signoffs: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DirectionalMetrics {
    pub yours: StylometryMetrics,
    pub theirs: StylometryMetrics,
    pub yours_count: u32,
    pub theirs_count: u32,
    pub source_hash: String,
}

#[derive(Debug, Clone)]
pub struct WeightedText<'a> {
    pub id: String,
    pub text: &'a str,
    pub date: DateTime<Utc>,
}

pub fn compute_metrics(text: &str) -> StylometryMetrics {
    let mut word_count = 0u32;
    let mut contractions = 0u32;
    for token in text.split_whitespace() {
        let word = token.trim_matches(|ch: char| !ch.is_alphanumeric() && ch != '\'');
        if !word.is_empty() {
            word_count += 1;
            contractions += u32::from(word.contains('\''));
        }
    }
    let sentence_count = text.matches(['.', '!', '?']).count().max(1) as u32;
    let avg_sentence_len = word_count as f64 / sentence_count as f64;
    let contraction_rate = rate(contractions as f64, word_count as f64);
    let exclamations = text.matches('!').count() as f64;
    let questions = text.matches('?').count() as f64;
    let emoji_rate_per_1k_chars = rate(
        non_ascii_symbol_count(text) as f64 * 1000.0,
        text.len().max(1) as f64,
    );
    let lowercase_opener_rate = first_alpha(text).map_or(0.0, |ch| ch.is_lowercase() as u8 as f64);
    let casual_score = (contraction_rate * 3.0)
        + rate(exclamations, sentence_count as f64)
        + lowercase_opener_rate
        + (emoji_rate_per_1k_chars / 20.0).min(1.0);
    let formal_length = (avg_sentence_len / 24.0).min(1.0);
    let formality_score = (formal_length + 1.0 - casual_score.min(1.0)) / 2.0;

    StylometryMetrics {
        formality_score: clamp01(formality_score),
        avg_sentence_len,
        sentence_count,
        word_count,
        emoji_rate_per_1k_chars,
        exclamation_rate_per_msg: exclamations,
        questions_per_msg: questions,
        contraction_rate,
        lowercase_opener_rate,
        top_openers: extract_openers(text),
        top_signoffs: extract_signoffs(text),
    }
}

/// Recency-weighted metrics for `texts`, and a hash of those messages.
///
/// The hash names the messages (id, text, and date). It does not include the
/// recency weight, so it stays put when the clock moves and nothing else does.
pub fn aggregate_metrics(texts: &[WeightedText<'_>]) -> (StylometryMetrics, String) {
    aggregate_metrics_at(texts, Utc::now())
}

pub(crate) fn aggregate_metrics_at(
    texts: &[WeightedText<'_>],
    now: DateTime<Utc>,
) -> (StylometryMetrics, String) {
    let mut aggregate = MetricsAccumulator::new(now);
    for text in texts {
        aggregate.add(&text.id, text.text, text.date, &compute_metrics(text.text));
    }
    aggregate.finish()
}

pub(crate) struct MetricsAccumulator {
    now: DateTime<Utc>,
    hasher: Sha256,
    total_weight: f64,
    formality: f64,
    avg_sentence_len: f64,
    word_count: f64,
    sentence_count: f64,
    emoji: f64,
    exclamations: f64,
    questions: f64,
    contractions: f64,
    lowercase_openers: f64,
}

impl MetricsAccumulator {
    pub(crate) fn new(now: DateTime<Utc>) -> Self {
        Self {
            now,
            hasher: Sha256::new(),
            total_weight: 0.0,
            formality: 0.0,
            avg_sentence_len: 0.0,
            word_count: 0.0,
            sentence_count: 0.0,
            emoji: 0.0,
            exclamations: 0.0,
            questions: 0.0,
            contractions: 0.0,
            lowercase_openers: 0.0,
        }
    }

    pub(crate) fn add(
        &mut self,
        id: &str,
        text: &str,
        date: DateTime<Utc>,
        metrics: &StylometryMetrics,
    ) {
        let age_days = (self.now - date).num_days().max(0) as f64;
        let weight = if age_days > 365.0 * 5.0 {
            0.0
        } else {
            0.5_f64.powf(age_days / 90.0)
        };
        if weight <= 0.0 {
            return;
        }
        self.total_weight += weight;
        self.formality += metrics.formality_score * weight;
        self.avg_sentence_len += metrics.avg_sentence_len * weight;
        self.word_count += metrics.word_count as f64 * weight;
        self.sentence_count += metrics.sentence_count as f64 * weight;
        self.emoji += metrics.emoji_rate_per_1k_chars * weight;
        self.exclamations += metrics.exclamation_rate_per_msg * weight;
        self.questions += metrics.questions_per_msg * weight;
        self.contractions += metrics.contraction_rate * weight;
        self.lowercase_openers += metrics.lowercase_opener_rate * weight;
        hash_source_message(&mut self.hasher, id, text, date);
    }

    pub(crate) fn finish(self) -> (StylometryMetrics, String) {
        let total_weight = self.total_weight;
        if total_weight == 0.0 {
            return (StylometryMetrics::default(), String::new());
        }
        (
            StylometryMetrics {
                formality_score: self.formality / total_weight,
                avg_sentence_len: self.avg_sentence_len / total_weight,
                sentence_count: self.sentence_count.round() as u32,
                word_count: self.word_count.round() as u32,
                emoji_rate_per_1k_chars: self.emoji / total_weight,
                exclamation_rate_per_msg: self.exclamations / total_weight,
                questions_per_msg: self.questions / total_weight,
                contraction_rate: self.contractions / total_weight,
                lowercase_opener_rate: self.lowercase_openers / total_weight,
                top_openers: Vec::new(),
                top_signoffs: Vec::new(),
            },
            base16ct::lower::encode_string(&self.hasher.finalize()),
        )
    }
}

/// Identity of one source message.
///
/// Recency weight is left out on purpose. Weight is `0.5^(age_days/90)` with
/// `age_days` taken from `now`, so hashing it changes every time the clock
/// crosses a day boundary for this message and an unchanged rebuild rewrites
/// the stored style. The date stays in the identity: a corrected timestamp is
/// a real source change, and the clock moving forward is not. Messages older
/// than five years still leave the hash, because `add` returns before this
/// runs once their weight hits zero. That is the window closing, not the
/// daily tick of the weight.
fn hash_source_message(hasher: &mut Sha256, id: &str, text: &str, date: DateTime<Utc>) {
    hasher.update(id.as_bytes());
    hasher.update([0]);
    hasher.update(text.as_bytes());
    hasher.update([0]);
    hasher.update(date.timestamp().to_be_bytes());
    hasher.update([0]);
}

fn rate(numerator: f64, denominator: f64) -> f64 {
    if denominator <= 0.0 {
        0.0
    } else {
        numerator / denominator
    }
}

fn clamp01(value: f64) -> f64 {
    value.clamp(0.0, 1.0)
}

fn non_ascii_symbol_count(text: &str) -> usize {
    text.chars()
        .filter(|ch| !ch.is_ascii() && !ch.is_alphabetic())
        .count()
}

fn first_alpha(text: &str) -> Option<char> {
    text.chars().find(|ch| ch.is_alphabetic())
}

fn extract_openers(text: &str) -> Vec<String> {
    let first = text
        .lines()
        .find(|line| !line.trim().is_empty())
        .unwrap_or("");
    let opener = first
        .split_whitespace()
        .next()
        .unwrap_or("")
        .trim_matches(|ch: char| !ch.is_alphanumeric());
    let known = ["hi", "hey", "hello", "dear", "thanks", "good"];
    if known.contains(&opener.to_ascii_lowercase().as_str()) {
        vec![opener.to_string()]
    } else {
        Vec::new()
    }
}

fn extract_signoffs(text: &str) -> Vec<String> {
    let known = [
        "cheers",
        "best",
        "regards",
        "thanks",
        "thank you",
        "talk soon",
    ];
    text.lines()
        .rev()
        .map(str::trim)
        .find(|line| known.iter().any(|known| line.eq_ignore_ascii_case(known)))
        .map(|line| vec![line.to_string()])
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn at(hour: u32, min: u32, sec: u32, day: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, day, hour, min, sec).unwrap()
    }

    /// The formatted recency weight the hash used to include. The fixture below
    /// is pinned so this token changes across the clock steps: that is the
    /// boundary that used to rewrite an unchanged style.
    fn legacy_weight_token(now: DateTime<Utc>, date: DateTime<Utc>) -> String {
        let age_days = (now - date).num_days().max(0) as f64;
        let weight = if age_days > 365.0 * 5.0 {
            0.0
        } else {
            0.5_f64.powf(age_days / 90.0)
        };
        format!("{weight:.6}")
    }

    #[test]
    fn source_hash_ignores_clock_boundaries_for_unchanged_messages() {
        let older = Utc.with_ymd_and_hms(2026, 5, 1, 12, 0, 0).unwrap();
        let newer = Utc.with_ymd_and_hms(2026, 5, 1, 12, 7, 0).unwrap();
        let casual = "hey!!! can you send it today???";
        let formal =
            "Dear Alice. Please find the quarterly reconciliation attached for your review.";
        let texts = [
            WeightedText {
                id: "older".to_string(),
                text: casual,
                date: older,
            },
            WeightedText {
                id: "newer".to_string(),
                text: formal,
                date: newer,
            },
        ];
        // 12:06:59 -> 12:07:00 is one second, one minute-boundary, and the day
        // the newer message's whole-day age increments. Same shape as the
        // contact-style rebuild that failed in CI.
        let before = at(12, 6, 59, 18);
        let across_second = at(12, 7, 0, 18);
        let across_minute = at(12, 7, 59, 18);
        let across_day = at(12, 6, 59, 19);
        let across_quarter = before + chrono::Duration::days(90);

        assert_ne!(
            legacy_weight_token(before, newer),
            legacy_weight_token(across_second, newer),
            "fixture must cross the recency-day boundary the old hash mixed in"
        );
        assert_ne!(
            legacy_weight_token(before, newer),
            legacy_weight_token(across_day, newer),
        );

        let baseline = aggregate_metrics_at(&texts, before).1;
        assert!(!baseline.is_empty());
        for now in [across_second, across_minute, across_day, across_quarter] {
            assert_eq!(
                aggregate_metrics_at(&texts, now).1,
                baseline,
                "source hash changed at {now}"
            );
        }

        let edited = "Different words entirely, so the source really did change.";
        let changed = [
            texts[0].clone(),
            WeightedText {
                id: "newer".to_string(),
                text: edited,
                date: newer,
            },
        ];
        assert_ne!(aggregate_metrics_at(&changed, before).1, baseline);
    }
}
