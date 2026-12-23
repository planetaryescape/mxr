pub mod arrival;
pub mod data;
pub mod dismissal;
pub mod extract;
pub mod heuristics;
pub mod lifecycle;
pub mod links;
mod parcel;
pub mod schema_org;
pub mod tracking;

use chrono::{DateTime, Utc};
use mail_parcels::Kind;
use mxr_store::DeliveryItem;
use serde::{Deserialize, Serialize};

pub use tracking::ValidatedTracking;

const UNCERTAIN_PARCEL_FLOOR: f32 = 0.30;
const CONFIDENT_NON_PARCEL_CEILING: f32 = 0.25;
const NUMBERLESS_CREATE_FLOOR: f32 = 0.88;
const UNCERTAIN_STAGE_MARGIN: f32 = 0.25;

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

#[derive(Debug, Clone)]
pub struct DetectInput<'a> {
    pub from_name: &'a str,
    pub from_domain: &'a str,
    pub subject: &'a str,
    pub body_text: &'a str,
    pub texts: &'a [&'a str],
    pub body_html: Option<&'a str>,
    pub link_count: u32,
    pub body_word_count: u32,
    pub has_unsubscribe: bool,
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
    pub shipment_id: Option<String>,
    pub merchant: Option<String>,
    pub eta_from: Option<DateTime<Utc>>,
    pub eta_until: Option<DateTime<Utc>>,
    pub items: Vec<DeliveryItem>,
    pub dedup_key: Option<String>,
    pub post_delivery_noise: bool,
    pub stage_uncertain: bool,
    pub needs_item_enrichment: bool,
    pub matched_signals: Vec<&'static str>,
}

impl DeliverySignal {
    pub fn primary_tracking_number(&self) -> Option<String> {
        self.tracking_numbers.first().map(|t| t.number.clone())
    }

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
    let link_info = links::extract(input.body_html);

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
    let parcel_eval = parcel::assess(input);
    let has_parcel = parcel_eval.parcel.is_some();

    let carrier_hint = schema
        .as_ref()
        .and_then(|s| s.carrier.clone())
        .or_else(|| parcel_eval.courier.map(data::normalize_carrier))
        .or_else(|| link_info.carrier.clone())
        .or_else(|| assessment.carrier_from_sender.map(str::to_string));

    let mut checked = tracking::extract_with_carrier(&combined, carrier_hint.as_deref());
    for link_t in link_info.tracking {
        if !checked
            .iter()
            .any(|c| c.number.eq_ignore_ascii_case(&link_t.number))
        {
            checked.push(link_t);
        }
    }
    let has_checked_tracking = !checked.is_empty();
    let mut tracking = if has_parcel {
        parcel::tracking(&parcel_eval, checked)
    } else {
        checked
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
        .or_else(|| link_info.tracking_url.clone())
        .or_else(|| tracking.iter().find_map(|t| t.tracking_url.clone()));
    if tracking_url.is_some() {
        score += 0.3;
        signals.push("tracking_url");
    }

    let mut stage = schema
        .as_ref()
        .and_then(|s| s.status)
        .or_else(|| has_parcel.then(|| parcel::status(parcel_eval.stage)))
        .or(assessment.subject_stage)
        .or(assessment.body_stage)
        .or(if valid_tracking {
            Some(DeliveryStatus::InTransit)
        } else {
            None
        });
    if stage == Some(DeliveryStatus::InTransit)
        && schema.as_ref().and_then(|s| s.status).is_none()
        && assessment.body_stage == Some(DeliveryStatus::OutForDelivery)
    {
        let body_l = best_body.to_ascii_lowercase();
        let has_arriving_today =
            body_l.contains("arriving today") || body_l.contains("delivering today");
        let is_future_boilerplate =
            body_l.contains("when we have it") || body_l.contains("we'll be in touch");
        if has_arriving_today && !is_future_boilerplate {
            stage = Some(DeliveryStatus::OutForDelivery);
        }
    }
    if matches!(
        stage,
        Some(DeliveryStatus::InfoReceived | DeliveryStatus::InTransit)
    ) && schema.as_ref().and_then(|s| s.status).is_none()
        && tracking.is_empty()
        && is_order_confirmation_not_yet_shipped(input.subject, best_body)
    {
        stage = Some(DeliveryStatus::Ordered);
    }

    let carrier = carrier_hint.or_else(|| {
        tracking
            .iter()
            .find(|t| !t.carrier.is_empty())
            .map(|t| t.carrier.clone())
    });

    let tracking_number = schema
        .as_ref()
        .and_then(|s| s.tracking_number.clone())
        .or_else(|| tracking.first().map(|t| t.number.clone()));
    let order_number = schema
        .as_ref()
        .and_then(|s| s.order_number.clone())
        .or_else(|| has_parcel.then(|| parcel::order(&parcel_eval)).flatten())
        .or_else(|| assessment.order_number.clone());
    let merchant = schema
        .as_ref()
        .and_then(|s| s.merchant.clone())
        .or_else(|| assessment.merchant.clone());
    let shipment_id = link_info.shipment_id;

    let in_schema = schema.as_ref().map(|s| (s.eta_from, s.eta_until));
    let in_words = has_parcel.then(|| parcel::arrives(&parcel_eval, input));
    let (eta_from, eta_until) = [in_schema, in_words]
        .into_iter()
        .flatten()
        .find(|arrival| *arrival != (None, None))
        .unwrap_or((None, assessment.eta_until));
    let items = schema.as_ref().map(|s| s.items.clone()).unwrap_or_default();

    let dedup_key = compute_dedup_key_with_shipment(
        tracking_number.as_deref(),
        merchant.as_deref().or(carrier.as_deref()),
        order_number.as_deref(),
        shipment_id.as_deref(),
    );

    let confidence = if has_parcel {
        parcel_eval.parcel_odds
    } else {
        parcel_eval.parcel_odds.max(score.clamp(0.0, 1.0))
    };
    let known_sender = matches!(
        assessment.sender,
        heuristics::SenderClass::Carrier | heuristics::SenderClass::Ecommerce
    );
    let carrier_sender = assessment.sender == heuristics::SenderClass::Carrier;
    let schema_names_delivery =
        schema.as_ref().is_some_and(|s| s.names_delivery) && !assessment.post_delivery_noise;
    let meal_domain = data::is_meal_sender(input.from_name, input.from_domain, input.subject)
        && !schema_names_delivery;
    let digital_store =
        (data::is_digital_storefront(input.from_name, input.from_domain, input.subject)
            || (tracking.is_empty() && is_digital_download_body(best_body)))
            && !schema_names_delivery;
    let subject_noise =
        assessment.subject_is_review_survey || is_invoice_request_subject(input.subject);
    let noisy_non_parcel =
        assessment.post_delivery_noise || assessment.is_promo || assessment.is_subscription;
    let is_parcel =
        !meal_domain && !digital_store && !subject_noise && (has_parcel || schema_names_delivery);
    let numberless_allowed = dedup_key.is_some()
        || schema_names_delivery
        || (!noisy_non_parcel
            && (parcel_eval.parcel_odds >= NUMBERLESS_CREATE_FLOOR || carrier_sender));
    let confident_non_parcel = !has_parcel
        && !schema_present
        && parcel_eval.kind != Kind::Parcel
        && parcel_eval.parcel_odds < CONFIDENT_NON_PARCEL_CEILING
        && !(carrier_sender && valid_tracking);
    let uncertain_parcel = parcel_eval.parcel_odds >= UNCERTAIN_PARCEL_FLOOR;
    let shortlist = uncertain_parcel
        || score >= 0.5
        || (carrier_sender && valid_tracking)
        || (stage.is_some() && (order_number.is_some() || known_sender));

    let decision = if meal_domain || digital_store || subject_noise {
        Decision::Reject
    } else if is_parcel && numberless_allowed {
        Decision::Create
    } else if is_parcel && !noisy_non_parcel {
        Decision::ShortlistLlm
    } else if confident_non_parcel || noisy_non_parcel {
        Decision::Reject
    } else if shortlist {
        Decision::ShortlistLlm
    } else {
        Decision::Reject
    };

    let source = if schema_present {
        DetectionSource::Schema
    } else {
        DetectionSource::Heuristic
    };
    let stage_uncertain = has_parcel
        && schema.as_ref().and_then(|s| s.status).is_none()
        && parcel_eval.stage_margin < UNCERTAIN_STAGE_MARGIN;
    let needs_item_enrichment = decision == Decision::Create && items.is_empty() && !schema_present;

    DeliverySignal {
        decision,
        confidence,
        source,
        stage,
        carrier,
        tracking_numbers: tracking,
        tracking_url,
        order_number,
        shipment_id,
        merchant,
        eta_from,
        eta_until,
        items,
        dedup_key,
        post_delivery_noise: assessment.post_delivery_noise && !has_parcel,
        stage_uncertain,
        needs_item_enrichment,
        matched_signals: signals,
    }
}

fn is_order_confirmation_not_yet_shipped(subject: &str, body: &str) -> bool {
    let subj = subject.to_ascii_lowercase();
    let order_subject = subj.contains("order confirmation")
        || subj.contains("order confirm")
        || subj.contains("order's in safe hands")
        || subj.contains("thank you for your order")
        || subj.contains("thanks for your order")
        || (subj.contains("order") && subj.contains("confirmed"));
    if !order_subject {
        return false;
    }
    let body_l = body.to_ascii_lowercase();
    let shipped_already = body_l.contains("has been shipped")
        || body_l.contains("has shipped")
        || body_l.contains("has been dispatched")
        || body_l.contains("has been despatched")
        || body_l.contains("on its way")
        || body_l.contains("out for delivery")
        || body_l.contains("has been delivered");
    if shipped_already {
        return false;
    }
    body_l.contains("getting your order ready to be shipped")
        || body_l.contains("notify you when it has been sent")
        || body_l.contains("email you when it ships")
        || body_l.contains("let you know when")
        || body_l.contains("thank you for your purchase")
        || body_l.contains("thank you for your order")
        || body_l.contains("order summary")
}

fn is_digital_download_body(body: &str) -> bool {
    let body_l = body.to_ascii_lowercase();
    body_l.contains("pc-dig-")
        || body_l.contains("digital download")
        || body_l.contains("download code")
        || body_l.contains("steam key")
        || body_l.contains("license key")
        || body_l.contains("licence key")
        || body_l.contains("activation key")
}

fn is_invoice_request_subject(subject: &str) -> bool {
    let subj = subject.to_ascii_lowercase();
    subj.contains("invoice request")
        || ((subj.starts_with("re:") || subj.starts_with("re[")) && subj.contains("invoice"))
}

pub fn compute_dedup_key(
    tracking_number: Option<&str>,
    merchant: Option<&str>,
    order_number: Option<&str>,
) -> Option<String> {
    compute_dedup_key_with_shipment(tracking_number, merchant, order_number, None)
}

pub fn compute_dedup_key_with_shipment(
    tracking_number: Option<&str>,
    merchant: Option<&str>,
    order_number: Option<&str>,
    shipment_id: Option<&str>,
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
            if let Some(sid) = shipment_id.map(str::trim).filter(|s| !s.is_empty()) {
                return Some(format!(
                    "{}|{}|{}",
                    m.to_lowercase(),
                    o.to_lowercase(),
                    sid.to_lowercase()
                ));
            }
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
    fn order_confirmation_and_courier_survey_and_digital_key_guards_work() {
        let shopify = detect(&input(
            "Northside Goods",
            "northside.example",
            "Order #4606 confirmed",
            "Thank you for your purchase!\nWe're getting your order ready to be shipped. We will notify you when it has been sent.\nOrder summary\nCeramic Mug x 1\nShipping £4.99",
        ));
        assert_eq!(shopify.decision, Decision::Create);
        assert_eq!(shopify.stage, Some(DeliveryStatus::Ordered));

        let survey = detect(&input(
            "Evri",
            "evri.com",
            "How did your courier do?",
            "Your courier delivered your parcel yesterday. Rate your courier for this delivery. Tracking number: H04GMA0008431271",
        ));
        assert_eq!(survey.decision, Decision::Reject);

        let delivered_with_footer = detect(&input(
            "Northside Goods",
            "northside.example",
            "Your parcel has been delivered",
            "Good news, your order #4606 was delivered today.\nTracking number: 1Z5R89390357567127\nLeave a review on our website.",
        ));
        assert_eq!(delivered_with_footer.decision, Decision::Create);
        assert_eq!(delivered_with_footer.stage, Some(DeliveryStatus::Delivered));

        let digital_key = detect(&input(
            "Game Store",
            "gamestore.example",
            "Order confirmed!",
            "Your order #991827 has been confirmed. PC-DIG-QUEST-STANDARD-WW Platform: PC Quantity: 1",
        ));
        assert_eq!(digital_key.decision, Decision::Reject);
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
        assert_ne!(sig.decision, Decision::Create, "not auto-created");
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
    fn meal_delivery_from_food_app_is_rejected() {
        let sig = detect(&input(
            "Deliveroo",
            "deliveroo.co.uk",
            "Your order is on its way",
            "Your rider is bringing your burger and fries.\nOrder #88412",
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
    fn a_high_confidence_parcel_with_no_number_creates_for_thread_or_shop_matching() {
        let sig = detect(&input(
            "Northside Lamps",
            "northsidelamps.example",
            "Your parcel is on its way",
            "We posted your lamp today. It should arrive tomorrow.",
        ));
        assert_eq!(sig.dedup_key, None);
        assert_eq!(sig.decision, Decision::Create);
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
