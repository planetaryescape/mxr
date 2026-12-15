//! Package/delivery detection and lifecycle for mxr.
//!
//! Pipeline:
//!   1. [`detect`] — deterministic and fully local. The `mail-parcels` crate
//!      says whether the email is about a parcel, its stage, its numbers and
//!      when it arrives; schema.org JSON-LD wins where an email has it.
//!      Keyword rules shortlist for the LLM what `mail-parcels` turned down.
//!      Returns a [`DeliverySignal`] with a create / shortlist-for-LLM / reject
//!      decision and as many fields as it can fill without a model.
//!   2. `extract` (Phase 4) — optional local-LLM confirm+enrich for shortlisted
//!      candidates; re-validates any LLM tracking number against the checksum
//!      library.
//!   3. `lifecycle` (Phase 4) — collapses the many emails of one shipment into
//!      one row, advances status monotonically, resolves on delivered.
//!
//! The crate is provider-agnostic and does no network I/O in Stage 1.

mod arrival;
pub mod data;
pub mod extract;
pub mod heuristics;
pub mod lifecycle;
mod parcel;
pub mod schema_org;
pub mod tracking;

use chrono::{DateTime, Utc};
use mxr_store::DeliveryItem;
use serde::{Deserialize, Serialize};

pub use tracking::ValidatedTracking;

/// Normalized lifecycle status. Stored as the snake_case string at the
/// store/protocol boundary; the typed enum lives here so `core`/`protocol`
/// stay free of feature-specific vocabulary.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeliveryStatus {
    Ordered,
    InfoReceived,
    InTransit,
    OutForDelivery,
    AttemptFail,
    AvailableForPickup,
    Delivered,
    Exception,
    Returned,
    Expired,
    Cancelled,
}

impl DeliveryStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ordered => "ordered",
            Self::InfoReceived => "info_received",
            Self::InTransit => "in_transit",
            Self::OutForDelivery => "out_for_delivery",
            Self::AttemptFail => "attempt_fail",
            Self::AvailableForPickup => "available_for_pickup",
            Self::Delivered => "delivered",
            Self::Exception => "exception",
            Self::Returned => "returned",
            Self::Expired => "expired",
            Self::Cancelled => "cancelled",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "ordered" => Self::Ordered,
            "info_received" => Self::InfoReceived,
            "in_transit" => Self::InTransit,
            "out_for_delivery" => Self::OutForDelivery,
            "attempt_fail" => Self::AttemptFail,
            "available_for_pickup" => Self::AvailableForPickup,
            "delivered" => Self::Delivered,
            "exception" => Self::Exception,
            "returned" => Self::Returned,
            "expired" => Self::Expired,
            "cancelled" => Self::Cancelled,
            _ => return None,
        })
    }

    /// Monotonic ordering for advancement. The four stages at the door share a
    /// rank, so the latest of them stands: a parcel can be missed after it was
    /// out for delivery, and go out again. Final stages rank highest, and only
    /// an arrival outranks every other one.
    pub fn rank(self) -> u8 {
        match self {
            Self::Ordered => 10,
            Self::InfoReceived => 20,
            Self::InTransit => 30,
            Self::Exception => 40,
            Self::AttemptFail => 40,
            Self::AvailableForPickup => 40,
            Self::OutForDelivery => 40,
            Self::Returned => 90,
            Self::Expired => 95,
            Self::Cancelled => 96,
            Self::Delivered => 100,
        }
    }

    pub fn is_terminal(self) -> bool {
        matches!(
            self,
            Self::Delivered | Self::Returned | Self::Expired | Self::Cancelled
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DetectionSource {
    Schema,
    Llm,
    Heuristic,
}

impl DetectionSource {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Schema => "schema",
            Self::Llm => "llm",
            Self::Heuristic => "heuristic",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Create,
    ShortlistLlm,
    Reject,
}

/// Everything Stage 1 needs from a message. The daemon builds this from the
/// envelope + (reader-cleaned) body.
#[derive(Debug, Clone)]
pub struct DetectInput<'a> {
    /// Sender display name (e.g. "Acme Orders").
    pub from_name: &'a str,
    pub from_domain: &'a str,
    pub subject: &'a str,
    pub body_text: &'a str,
    /// Every text the email has: the visible text of its page, then its plain
    /// text. Empty means `body_text`.
    pub texts: &'a [&'a str],
    /// Raw HTML body, for schema.org JSON-LD only.
    pub body_html: Option<&'a str>,
    pub link_count: u32,
    pub body_word_count: u32,
    pub has_unsubscribe: bool,
    /// When the email was sent: "Thursday" in it means the Thursday after that.
    pub received_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DeliverySignal {
    pub decision: Decision,
    pub confidence: f32,
    pub source: DetectionSource,
    pub stage: Option<DeliveryStatus>,
    pub carrier: Option<String>,
    pub tracking_numbers: Vec<ValidatedTracking>,
    pub tracking_url: Option<String>,
    pub order_number: Option<String>,
    pub merchant: Option<String>,
    pub eta_from: Option<DateTime<Utc>>,
    pub eta_until: Option<DateTime<Utc>>,
    pub items: Vec<DeliveryItem>,
    /// Correlation key: tracking number, else "merchant|order".
    pub dedup_key: Option<String>,
    /// Post-delivery review/survey — never create or resurrect from this.
    pub post_delivery_noise: bool,
    pub matched_signals: Vec<&'static str>,
}

impl DeliverySignal {
    pub fn primary_tracking_number(&self) -> Option<String> {
        self.tracking_numbers.first().map(|t| t.number.clone())
    }

    /// The correlation key that the shop and its order number give.
    pub fn order_key(&self) -> Option<String> {
        compute_dedup_key(
            None,
            self.merchant.as_deref().or(self.carrier.as_deref()),
            self.order_number.as_deref(),
        )
    }
}

pub fn detect(input: &DetectInput) -> DeliverySignal {
    let assessment = heuristics::assess(input);
    let schema = schema_org::extract(input.body_html);

    let best_body = if !input.body_text.trim().is_empty() {
        input.body_text
    } else {
        input
            .texts
            .iter()
            .copied()
            .find(|text| !text.trim().is_empty())
            .unwrap_or("")
    };
    let combined = format!("{}\n{}", input.subject, best_body);
    let parcel = parcel::find(input);
    let checked = tracking::extract(&combined);
    let has_checked_tracking = !checked.is_empty();
    let mut tracking = match &parcel {
        Some(parcel) => parcel::tracking(parcel, checked),
        None => checked,
    };

    let mut score = assessment.score;
    let mut signals = assessment.signals.clone();
    let schema_present = schema.is_some();
    if let Some(number) = schema
        .as_ref()
        .and_then(|s| s.tracking_number.as_deref())
        .map(str::trim)
        .filter(|n| !n.is_empty())
    {
        if !tracking
            .iter()
            .any(|t| t.number.trim().eq_ignore_ascii_case(number))
        {
            tracking.insert(
                0,
                ValidatedTracking {
                    number: number.to_string(),
                    carrier: schema
                        .as_ref()
                        .and_then(|s| s.carrier.clone())
                        .unwrap_or_default(),
                    tracking_url: schema.as_ref().and_then(|s| s.tracking_url.clone()),
                },
            );
        }
    }
    let valid_tracking =
        has_checked_tracking || schema.as_ref().is_some_and(|s| s.tracking_number.is_some());
    if schema_present {
        score += 1.0;
        signals.push("schema_org");
    }
    if valid_tracking {
        score += 0.5;
        signals.push("valid_tracking_number");
    }

    let tracking_url = schema
        .as_ref()
        .and_then(|s| s.tracking_url.clone())
        .or_else(|| tracking.iter().find_map(|t| t.tracking_url.clone()));
    if tracking_url.is_some() {
        score += 0.3;
        signals.push("tracking_url");
    }

    let stage = schema
        .as_ref()
        .and_then(|s| s.status)
        .or_else(|| parcel.as_ref().map(|parcel| parcel::status(parcel.stage)))
        .or(assessment.subject_stage)
        .or(assessment.body_stage)
        .or(if valid_tracking {
            Some(DeliveryStatus::InTransit)
        } else {
            None
        });

    let carrier = schema
        .as_ref()
        .and_then(|s| s.carrier.clone())
        .or_else(|| parcel.as_ref()?.courier.map(data::normalize_carrier))
        .or_else(|| {
            tracking
                .iter()
                .find(|t| !t.carrier.is_empty())
                .map(|t| t.carrier.clone())
        })
        .or_else(|| assessment.carrier_from_sender.map(str::to_string));

    let tracking_number = schema
        .as_ref()
        .and_then(|s| s.tracking_number.clone())
        .or_else(|| tracking.first().map(|t| t.number.clone()));
    let order_number = schema
        .as_ref()
        .and_then(|s| s.order_number.clone())
        .or_else(|| parcel::order(parcel.as_ref()?))
        .or_else(|| assessment.order_number.clone());
    let merchant = schema
        .as_ref()
        .and_then(|s| s.merchant.clone())
        .or_else(|| assessment.merchant.clone());
    let in_schema = schema.as_ref().map(|s| (s.eta_from, s.eta_until));
    let in_words = parcel.as_ref().map(|parcel| parcel::arrives(parcel, input));
    let (eta_from, eta_until) = [in_schema, in_words]
        .into_iter()
        .flatten()
        .find(|arrival| *arrival != (None, None))
        .unwrap_or((None, assessment.eta_until));
    let items = schema.as_ref().map(|s| s.items.clone()).unwrap_or_default();

    let dedup_key = compute_dedup_key(
        tracking_number.as_deref(),
        merchant.as_deref().or(carrier.as_deref()),
        order_number.as_deref(),
    );

    let confidence = parcel
        .as_ref()
        .map_or_else(|| score.clamp(0.0, 1.0), |parcel| parcel.odds);
    let known_sender = matches!(
        assessment.sender,
        heuristics::SenderClass::Carrier | heuristics::SenderClass::Ecommerce
    );
    let carrier_sender = assessment.sender == heuristics::SenderClass::Carrier;
    let is_parcel = parcel.is_some()
        || schema.as_ref().is_some_and(|s| s.names_delivery) && !assessment.post_delivery_noise;
    let shortlist = score >= 0.5
        || carrier_sender && valid_tracking
        || (stage.is_some() && (order_number.is_some() || known_sender));
    let decision = if is_parcel && dedup_key.is_some() {
        Decision::Create
    } else if is_parcel && known_sender
        || !is_parcel && shortlist && !assessment.post_delivery_noise
    {
        Decision::ShortlistLlm
    } else {
        Decision::Reject
    };

    let source = if schema_present {
        DetectionSource::Schema
    } else {
        DetectionSource::Heuristic
    };

    DeliverySignal {
        decision,
        confidence,
        source,
        stage,
        carrier,
        tracking_numbers: tracking,
        tracking_url,
        order_number,
        merchant,
        eta_from,
        eta_until,
        items,
        dedup_key,
        post_delivery_noise: assessment.post_delivery_noise && parcel.is_none(),
        matched_signals: signals,
    }
}

/// Correlation key: the tracking number when known, else "merchant|order".
pub fn compute_dedup_key(
    tracking_number: Option<&str>,
    merchant: Option<&str>,
    order_number: Option<&str>,
) -> Option<String> {
    if let Some(t) = tracking_number {
        let t = t.trim();
        if !t.is_empty() {
            return Some(t.to_uppercase());
        }
    }
    if let (Some(m), Some(o)) = (merchant, order_number) {
        let (m, o) = (m.trim(), o.trim());
        if !m.is_empty() && !o.is_empty() {
            return Some(format!("{}|{}", m.to_lowercase(), o.to_lowercase()));
        }
    }
    None
}

pub(crate) const REGEX_DFA_SIZE_LIMIT: usize = 16 * 1024;

pub(crate) fn bounded_regex(pattern: &str) -> regex::Regex {
    regex::RegexBuilder::new(pattern)
        .dfa_size_limit(REGEX_DFA_SIZE_LIMIT)
        .build()
        .expect("static regex pattern must compile")
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Local, TimeZone};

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
    fn carrier_email_with_valid_tracking_creates() {
        let sig = detect(&input(
            "UPS",
            "ups.com",
            "Your package has shipped",
            "Tracking: 1Z5R89390357567127",
        ));
        assert_eq!(sig.decision, Decision::Create);
        assert_eq!(sig.source, DetectionSource::Heuristic);
        assert_eq!(sig.stage, Some(DeliveryStatus::InTransit));
        assert_eq!(sig.carrier.as_deref(), Some("ups"));
        assert_eq!(sig.dedup_key.as_deref(), Some("1Z5R89390357567127"));
        assert!(sig.tracking_url.is_some());
    }

    #[test]
    fn bare_tracking_match_from_unknown_sender_is_not_auto_created() {
        let sig = detect(&input(
            "CoinTracker",
            "cointracker.io",
            "Your 2024 tax report is ready",
            "Reference 1Z5R89390357567127 for your records.",
        ));
        assert!(!sig.tracking_numbers.is_empty(), "tracking still detected");
        assert_eq!(sig.decision, Decision::ShortlistLlm, "not auto-created");
    }

    #[test]
    fn order_markup_alone_does_not_make_a_course_a_parcel() {
        let detect_with = |kind: &str, body: &str| {
            let html = format!(
                r#"<script type="application/ld+json">{{"@type":"{kind}","orderNumber":"66637950","orderStatus":"https://schema.org/OrderDelivered","merchant":{{"@type":"Organization","name":"Fernhill Courses"}}}}</script>"#
            );
            detect(&DetectInput {
                body_html: Some(&html),
                ..input(
                    "Fernhill Courses",
                    "fernhillcourses.example",
                    "You are now enrolled in Watercolour for Beginners",
                    body,
                )
            })
            .decision
        };
        let course = "Welcome to the course. Start the first lesson when you are ready.";
        assert_eq!(detect_with("Order", course), Decision::ShortlistLlm);
        assert_eq!(detect_with("ParcelDelivery", course), Decision::Create);
        let parcel = "We delivered your parcel today. Order number: 66637950";
        assert_eq!(detect_with("Order", parcel), Decision::Create);
    }

    #[test]
    fn promotional_email_is_rejected() {
        let sig = detect(&input(
            "Acme",
            "acme.com",
            "Flash sale: 50% off everything + free shipping",
            "Shop now, limited time.",
        ));
        assert_eq!(sig.decision, Decision::Reject);
    }

    #[test]
    fn a_shop_that_no_list_knows_creates_a_delivery_with_its_arrival_days() {
        let sent = Local
            .with_ymd_and_hms(2026, 3, 9, 9, 0, 0)
            .single()
            .expect("a valid moment");
        let sig = detect(&DetectInput {
            received_at: sent.with_timezone(&Utc),
            ..input(
                "Northside Lamps",
                "northsidelamps.example",
                "Your order is on its way",
                "Good news, we posted your lamp today.\n\
                 It should arrive between Thursday 12 March and Saturday 14 March.\n\
                 Order number: 48210",
            )
        });
        assert_eq!(sig.decision, Decision::Create);
        assert_eq!(sig.stage, Some(DeliveryStatus::InTransit));
        assert_eq!(sig.order_number.as_deref(), Some("48210"));
        assert!(sig.tracking_numbers.is_empty());
        let day = |at: Option<DateTime<Utc>>| {
            at.expect("an arrival day")
                .with_timezone(&Local)
                .date_naive()
        };
        assert_eq!(day(sig.eta_from).to_string(), "2026-03-12");
        assert_eq!(day(sig.eta_until).to_string(), "2026-03-14");
    }

    #[test]
    fn a_cancelled_order_is_cancelled_and_ends() {
        let sig = detect(&input(
            "Northside Lamps",
            "northsidelamps.example",
            "Your order has been cancelled",
            "We have cancelled your order 48210 because the lamp is out of stock.\n\
             You will get your money back in five days.\n\
             Order number: 48210",
        ));
        assert_eq!(sig.decision, Decision::Create);
        assert_eq!(sig.stage, Some(DeliveryStatus::Cancelled));
        assert!(DeliveryStatus::Cancelled.is_terminal());
    }

    #[test]
    fn a_review_request_and_a_digital_order_create_nothing() {
        for (subject, body) in [
            (
                "How was your lamp?",
                "Your order 48210 was delivered last week. Tell us what you think and leave a review.",
            ),
            (
                "Thank you for your order",
                "Your licence key is below. Download the app and enter the key to start.\n\
                 Order number: 48210\nPro licence, 1 year: £29.00",
            ),
        ] {
            let sig = detect(&input("Northside", "northside.example", subject, body));
            assert_ne!(sig.decision, Decision::Create, "{subject}");
        }
    }

    #[test]
    fn a_courier_number_that_passes_its_check_counts_when_nothing_names_it() {
        let sig = detect(&input(
            "Northside Lamps",
            "northsidelamps.example",
            "Your order is on its way",
            "Good news, we posted your lamp today.\nOrder number: 48210\n\
             https://www.ups.com/track?tracknum=1Z5R89390357567127",
        ));
        assert_eq!(
            sig.primary_tracking_number().as_deref(),
            Some("1Z5R89390357567127")
        );
        assert_eq!(sig.carrier.as_deref(), Some("ups"));
    }

    #[test]
    fn a_courier_that_the_email_does_not_name_stays_open() {
        let sig = detect(&input(
            "Northside Lamps",
            "northsidelamps.example",
            "Your order is on its way",
            "Good news, we posted your lamp today.\nOrder number: 48210\n\
             Tracking number: 155002721266",
        ));
        assert_eq!(
            sig.primary_tracking_number().as_deref(),
            Some("155002721266")
        );
        assert_eq!(sig.carrier, None);
    }

    #[test]
    fn a_short_number_belongs_to_its_shop() {
        let key = |shop: &str| {
            detect(&input(
                shop,
                "shop.example",
                "Your order has shipped",
                "Good news, we shipped your order.\nShipment number: 1001",
            ))
            .dedup_key
        };
        assert_eq!(key("Northside").as_deref(), Some("northside|1001"));
        assert_eq!(key("Southside").as_deref(), Some("southside|1001"));
    }

    #[test]
    fn the_last_day_to_collect_is_not_an_arrival() {
        let sig = detect(&input(
            "Northside Lamps",
            "northsidelamps.example",
            "Your parcel is ready to collect",
            "Your parcel is ready to collect from Corner Shop.\n\
             Collect it by Friday 9 January.\nOrder number: 48210",
        ));
        assert_eq!(sig.stage, Some(DeliveryStatus::AvailableForPickup));
        assert_eq!((sig.eta_from, sig.eta_until), (None, None));
    }

    #[test]
    fn a_parcel_with_no_number_to_follow_creates_nothing() {
        let sig = detect(&input(
            "Northside Lamps",
            "northsidelamps.example",
            "Your parcel is on its way",
            "We posted your lamp today. It should arrive tomorrow.",
        ));
        assert_eq!(sig.dedup_key, None);
        assert_eq!(sig.decision, Decision::Reject);
    }

    #[test]
    fn returned_delivery_stays_unresolved_and_carrier_order_key_matches() {
        let now = Utc::now();
        let mut sig = detect(&input(
            "UPS",
            "ups.com",
            "Order #123 update",
            "Your UPS package for order 123 is being returned to sender.",
        ));
        sig.merchant = None;
        sig.carrier = Some("ups".into());
        sig.order_number = Some("123".into());
        assert_eq!(sig.order_key().as_deref(), Some("ups|123"));
        let created = lifecycle::build_new(
            &mxr_core::AccountId::new(),
            "ups|123".into(),
            &sig,
            DeliveryStatus::Returned,
            None,
            now,
            now,
        );
        assert_eq!(created.resolved_at, None);
    }
}
