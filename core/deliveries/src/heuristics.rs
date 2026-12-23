//! Deterministic, fully-local signal extraction and scoring. No network, no
//! LLM. Produces an [`Assessment`] that `detect()` combines with tracking-number
//! and schema.org signals to decide create / shortlist-for-LLM / reject and to
//! fill fields without a model.

use crate::arrival::end_of;
use crate::data::{
    self, carrier_from_domain, ECOMMERCE_DOMAINS, PROMO_KEYWORDS, REVIEW_KEYWORDS, STAGE_KEYWORDS,
    SUBSCRIPTION_KEYWORDS,
};
use crate::{DeliveryStatus, DetectInput};
use chrono::{DateTime, Utc};
use once_cell::sync::Lazy;
use regex::Regex;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SenderClass {
    Carrier,
    Ecommerce,
    Unknown,
}

#[derive(Debug, Clone)]
pub struct Assessment {
    /// Heuristic-only score (sender/subject/body/exclusions). Tracking-number
    /// and schema contributions are added by `detect()`.
    pub score: f32,
    pub signals: Vec<&'static str>,
    pub sender: SenderClass,
    pub carrier_from_sender: Option<&'static str>,
    pub subject_stage: Option<DeliveryStatus>,
    pub body_stage: Option<DeliveryStatus>,
    pub is_promo: bool,
    pub is_subscription: bool,
    pub post_delivery_noise: bool,
    pub subject_is_review_survey: bool,
    pub order_number: Option<String>,
    pub merchant: Option<String>,
    pub eta_until: Option<DateTime<Utc>>,
}

static ORDER_NUMBER: Lazy<Regex> = Lazy::new(|| {
    crate::bounded_regex(r"(?i)\border\s*(?:#|no\.?|number)?\s*[:#]?\s*([A-Z0-9][A-Z0-9.\-]{4,})")
});

static ETA_PREFIX: Lazy<Regex> = Lazy::new(|| {
    crate::bounded_regex(r"(?i)(?:arriv|expected|estimated delivery|deliver(?:y|ed)?\s+by)")
});

fn is_iso_date(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() >= 10
        && b[0..4].iter().all(u8::is_ascii_digit)
        && b[4] == b'-'
        && b[5..7].iter().all(u8::is_ascii_digit)
        && b[7] == b'-'
        && b[8..10].iter().all(u8::is_ascii_digit)
}

fn find_eta_iso(text: &str) -> Option<&str> {
    for found in ETA_PREFIX.find_iter(text) {
        let mut cursor = found.end();
        if found.as_str().eq_ignore_ascii_case("arriv") {
            let mut walk = cursor;
            while let Some(ch) = text[walk..].chars().next() {
                if !(ch.is_alphanumeric() || ch == '_') {
                    break;
                }
                if is_iso_date(&text[walk..]) {
                    return Some(&text[walk..walk + 10]);
                }
                walk += ch.len_utf8();
            }
            cursor = walk;
        }
        let rest = &text[cursor..];
        let mut pos = 0;
        for step in 0..=30 {
            if is_iso_date(&rest[pos..]) {
                return Some(&rest[pos..pos + 10]);
            }
            if step == 30 {
                break;
            }
            let Some(ch) = rest[pos..].chars().next() else {
                break;
            };
            if ch.is_numeric() {
                break;
            }
            pos += ch.len_utf8();
        }
    }
    None
}

const ROLE_NOISE: &[&str] = &[
    "no-reply",
    "noreply",
    "no_reply",
    "notification",
    "shipment",
    "shipping",
    "delivery",
    "orders",
    "order",
    "support",
    "team",
    "info",
    "mailer",
    "auto",
    "do-not-reply",
];

/// Labels under a country's domain that many companies share: "acme.co.uk".
const SHARED_LABELS: &[&str] = &[
    "ac", "co", "com", "edu", "gen", "gob", "gov", "ind", "ltd", "me", "ne", "net", "nom", "or",
    "org", "plc", "web",
];

pub fn assess(input: &DetectInput) -> Assessment {
    let subject_l = input.subject.to_lowercase();
    let body_l = input.body_text.to_lowercase();
    let mut score = 0.0_f32;
    let mut signals: Vec<&'static str> = Vec::new();

    let (sender, carrier_from_sender) = classify_sender(input.from_domain);
    match sender {
        SenderClass::Carrier => {
            score += 0.5;
            signals.push("carrier_sender");
        }
        SenderClass::Ecommerce => {
            score += 0.3;
            signals.push("ecommerce_sender");
        }
        SenderClass::Unknown => {}
    }

    let subject_stage = match_stage(&subject_l);
    let body_stage = match_stage(&body_l);
    match subject_stage {
        Some(DeliveryStatus::Ordered) => {
            score += 0.2;
            signals.push("order_confirmation_subject");
        }
        Some(DeliveryStatus::InfoReceived) => {
            score += 0.15;
            signals.push("info_received_subject");
        }
        Some(_) => {
            score += 0.3;
            signals.push("shipping_stage_subject");
        }
        None => {
            if body_stage.is_some() {
                score += 0.15;
                signals.push("body_stage");
            }
        }
    }

    let order_number = ORDER_NUMBER
        .captures_iter(input.subject)
        .chain(ORDER_NUMBER.captures_iter(input.body_text))
        .filter_map(|c| {
            c.get(1)
                .map(|m| m.as_str().trim_end_matches(['.', ',']).to_string())
        })
        .find(|s| s.chars().any(|c| c.is_ascii_digit()));
    if order_number.is_some() {
        score += 0.1;
        signals.push("order_number");
    }

    let is_promo =
        contains_any(&subject_l, PROMO_KEYWORDS) || contains_any(&body_l, PROMO_KEYWORDS);
    if is_promo {
        score -= 0.4;
        signals.push("promo");
    }
    let is_subscription = contains_any(&subject_l, SUBSCRIPTION_KEYWORDS)
        || contains_any(&body_l, SUBSCRIPTION_KEYWORDS);
    if is_subscription {
        score -= 0.4;
        signals.push("subscription");
    }
    let subject_is_review_survey = contains_any(&subject_l, REVIEW_KEYWORDS);
    let post_delivery_noise = subject_is_review_survey || contains_any(&body_l, REVIEW_KEYWORDS);
    if post_delivery_noise {
        score -= 0.5;
        signals.push("review_survey");
    }
    if input.has_unsubscribe {
        score -= 0.1;
        signals.push("list_unsubscribe");
    }
    if input.link_count >= 15 && input.body_word_count < 120 {
        score -= 0.15;
        signals.push("newsletter_shape");
    }

    let merchant = merchant_from_sender(input.from_name, input.from_domain, sender);
    let eta_until = find_eta_iso(input.body_text)
        .or_else(|| find_eta_iso(input.subject))
        .and_then(end_of);

    Assessment {
        score,
        signals,
        sender,
        carrier_from_sender,
        subject_stage,
        body_stage,
        is_promo,
        is_subscription,
        post_delivery_noise,
        subject_is_review_survey,
        order_number,
        merchant,
        eta_until,
    }
}

fn classify_sender(domain: &str) -> (SenderClass, Option<&'static str>) {
    let d = domain.trim_start_matches("www.").to_lowercase();
    if data::CARRIER_DOMAINS.iter().any(|c| domain_matches(&d, c)) {
        return (SenderClass::Carrier, carrier_from_domain(&d));
    }
    if ECOMMERCE_DOMAINS.iter().any(|c| domain_matches(&d, c)) {
        return (SenderClass::Ecommerce, carrier_from_domain(&d));
    }
    (SenderClass::Unknown, None)
}

fn domain_matches(domain: &str, needle: &str) -> bool {
    domain == needle || domain.ends_with(&format!(".{needle}"))
}

fn match_stage(haystack_lower: &str) -> Option<DeliveryStatus> {
    for (stage, keywords) in STAGE_KEYWORDS {
        if keywords.iter().any(|k| haystack_lower.contains(k)) {
            return Some(*stage);
        }
    }
    None
}

fn contains_any(haystack_lower: &str, needles: &[&str]) -> bool {
    needles.iter().any(|n| haystack_lower.contains(n))
}

fn merchant_from_sender(name: &str, domain: &str, sender: SenderClass) -> Option<String> {
    if sender == SenderClass::Carrier {
        return None;
    }
    let trimmed = name.trim();
    if !trimmed.is_empty() {
        let lower = trimmed.to_lowercase();
        if !ROLE_NOISE.iter().any(|r| lower.contains(r)) {
            let clean = trimmed
                .split(['(', ',', '|'])
                .next()
                .unwrap_or(trimmed)
                .trim();
            if !clean.is_empty() {
                return Some(clean.to_string());
            }
        }
    }
    domain_root(domain)
}

/// The label that a company registers, capitalized ("shop.acme.co.uk"→"Acme").
fn domain_root(domain: &str) -> Option<String> {
    let mut parts: Vec<&str> = domain.trim_start_matches("www.").split('.').collect();
    if parts.len() >= 2 {
        let country = parts.pop().is_some_and(|last| last.len() == 2);
        if country && parts.len() >= 2 && parts.last().is_some_and(|l| SHARED_LABELS.contains(l)) {
            parts.pop();
        }
    }
    let label = parts.last().copied().unwrap_or("");
    if label.is_empty() {
        return None;
    }
    let mut chars = label.chars();
    let first = chars.next()?;
    Some(first.to_uppercase().collect::<String>() + chars.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input<'a>(
        name: &'a str,
        domain: &'a str,
        subject: &'a str,
        body: &'a str,
    ) -> DetectInput<'a> {
        DetectInput {
            from_name: name,
            from_domain: domain,
            subject,
            body_text: body,
            body_html: None,
            link_count: 1,
            body_word_count: 80,
            has_unsubscribe: false,
            texts: &[],
            received_at: DateTime::UNIX_EPOCH,
        }
    }

    #[test]
    fn carrier_shipped_scores_high() {
        let a = assess(&input(
            "UPS",
            "ups.com",
            "Your package has shipped",
            "Tracking number inside.",
        ));
        assert_eq!(a.sender, SenderClass::Carrier);
        assert_eq!(a.carrier_from_sender, Some("ups"));
        assert_eq!(a.subject_stage, Some(DeliveryStatus::InTransit));
        assert!(a.score >= 0.8, "score={}", a.score);
    }

    #[test]
    fn extracts_order_number_and_merchant() {
        let a = assess(&input(
            "Acme Store",
            "mail.acme.com",
            "Order #AB-12345 confirmed",
            "",
        ));
        assert_eq!(a.order_number.as_deref(), Some("AB-12345"));
        assert_eq!(a.merchant.as_deref(), Some("Acme Store"));
    }

    #[test]
    fn a_shop_is_named_by_the_label_it_registers() {
        for (domain, wanted) in [
            ("shop.acme.co.uk", "Acme"),
            ("acme.com.au", "Acme"),
            ("mail.acme.com", "Acme"),
            ("acme.de", "Acme"),
            ("co.uk", "Co"),
        ] {
            assert_eq!(domain_root(domain).as_deref(), Some(wanted), "{domain}");
        }
    }

    #[test]
    fn eta_iso_respects_non_digit_distance_cap() {
        assert_eq!(find_eta_iso("Arriving by 2026-05-12."), Some("2026-05-12"));
        assert_eq!(
            find_eta_iso("Estimated delivery: 2026-05-12"),
            Some("2026-05-12")
        );
        assert_eq!(
            find_eta_iso(&format!("expected{}2026-05-12", " ".repeat(30))),
            Some("2026-05-12")
        );
        assert_eq!(
            find_eta_iso(&format!("expected{}2026-05-12", " ".repeat(31))),
            None
        );
        assert_eq!(find_eta_iso("expected in 3 days on 2026-05-12"), None);
        assert_eq!(find_eta_iso("arriving2026-05-12"), Some("2026-05-12"));
    }
}
