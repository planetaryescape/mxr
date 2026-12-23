use crate::{tracking, Decision, DeliverySignal, DeliveryStatus, DetectionSource};
use chrono::{DateTime, Local, Utc};
use mxr_core::natural_time::{due_words, TimePrefs};
use mxr_llm::{
    guarded_system_prompt, wrap_untrusted_mail, ChatMessage, CompletionRequest, FeatureLlmRuntime,
    LlmError,
};
use mxr_store::DeliveryItem;
use serde::Deserialize;

pub const DELIVERY_EXTRACT_VERSION: &str = "delivery-llm-v2";

const SYSTEM_PROMPT: &str = "You state facts about whether a single email is about a physical parcel delivery and extract its fields.\n\
Output STRICT JSON only with this exact schema:\n\
{\"kind\":\"parcel|meal|return|sent|promo|digital|review|other\",\
\"status\":\"ordered|info_received|in_transit|out_for_delivery|attempt_fail|available_for_pickup|delivered|exception|returned|expired|cancelled|null\",\
\"merchant\":str|null,\"carrier\":str|null,\"tracking_numbers\":[str],\
\"tracking_url\":str|null,\"order_number\":str|null,\
\"items\":[{\"name\":str,\"quantity\":int|null}],\
\"eta_from\":str|null,\"eta_until\":str|null,\
\"evidence_quote\":str|null,\"confidence\":0.0}\n\n\
kind rules:\n\
- parcel: physical goods travelling to the reader or their household (order confirmed for shipping/collection, preparing, dispatched, out for delivery, missed, ready to collect, delivered, delayed/customs/problem, returned to sender, cancelled).\n\
- meal: hot food or grocery delivery slot (Deliveroo, Uber Eats, Just Eat, Ocado, supermarket delivery).\n\
- return: goods the reader is sending back to a shop or a refund for a return.\n\
- sent: goods the reader sold or is sending to someone else (including trade-ins).\n\
- promo: adverts, deals, free-shipping offers, abandoned carts, back-in-stock notices.\n\
- digital: software, subscriptions, e-books, tickets, bookings, SaaS invoices, cloud receipts.\n\
- review: post-delivery survey or review request.\n\
- other: anything else, including email bounce notices or security/account notices.\n\n\
stage rules: pick what is true NOW, ignoring progress bars or future-tense sentences such as \"we will tell you when it is out for delivery\" or \"photo as proof it has been delivered\".\n\
Copy tracking numbers verbatim if present, else []. Never invent values.\n\
items: concise physical product names mentioned in the email (up to 5, without prices), else [].\n\
eta_from and eta_until: exact words from the email saying when the parcel arrives, else null. Never compute a date yourself.\n\
Return JSON only.";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum FactKind {
    Parcel,
    Meal,
    Return,
    Sent,
    Promo,
    Digital,
    Review,
    #[serde(other)]
    Other,
}

#[derive(Debug, Deserialize)]
struct LlmDelivery {
    #[serde(default)]
    kind: Option<FactKind>,
    #[serde(default)]
    is_shipment_related: Option<bool>,
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    merchant: Option<String>,
    #[serde(default)]
    carrier: Option<String>,
    #[serde(default)]
    tracking_number: Option<String>,
    #[serde(default)]
    tracking_numbers: Vec<String>,
    #[serde(default)]
    tracking_url: Option<String>,
    #[serde(default)]
    order_number: Option<String>,
    #[serde(default)]
    items: Vec<LlmItem>,
    #[serde(default)]
    eta_from: Option<String>,
    #[serde(default)]
    eta_until: Option<String>,
    #[serde(default)]
    #[allow(dead_code)]
    evidence_quote: Option<String>,
    #[serde(default)]
    confidence: f32,
}

impl LlmDelivery {
    fn is_parcel(&self) -> bool {
        match self.kind {
            Some(FactKind::Parcel) => true,
            Some(_) => false,
            None => self.is_shipment_related.unwrap_or(false),
        }
    }
}

#[derive(Debug, Deserialize)]
struct LlmItem {
    name: String,
    #[serde(default)]
    quantity: Option<i64>,
}

pub struct LlmInput<'a> {
    pub from_name: &'a str,
    pub from_domain: &'a str,
    pub subject: &'a str,
    pub body_text: &'a str,
    pub received_at: DateTime<Utc>,
    pub time_prefs: TimePrefs,
}

#[derive(Debug, Clone)]
pub struct Enrichment {
    pub signal: DeliverySignal,
    pub sent: bool,
}

pub fn fingerprint(input: &LlmInput<'_>) -> String {
    let raw = format!(
        "{DELIVERY_EXTRACT_VERSION}|{}|{}|{}",
        input.from_domain.to_ascii_lowercase(),
        input.subject.trim(),
        truncate(input.body_text, 2000),
    );
    mxr_store::assessment_fingerprint(&raw)
}

pub async fn enrich(
    runtime: &FeatureLlmRuntime,
    message_key: &str,
    force: bool,
    input: &LlmInput<'_>,
    base: DeliverySignal,
) -> Enrichment {
    let fp = fingerprint(input);
    let unsent = |signal| Enrichment {
        signal,
        sent: false,
    };
    let sent = |signal| Enrichment { signal, sent: true };
    if !force && !runtime.background_attempt_due(message_key, &fp) {
        return unsent(base);
    }
    let email_block = format!(
        "From: {} <{}>\nSubject: {}\n\nBody:\n{}",
        input.from_name,
        input.from_domain,
        input.subject,
        truncate(input.body_text, 6000),
    );
    let req = CompletionRequest {
        max_tokens: Some(450),
        temperature: Some(0.0),
        messages: vec![
            ChatMessage::system(guarded_system_prompt(SYSTEM_PROMPT)),
            ChatMessage::user(format!(
                "{}\n\nReturn JSON only.",
                wrap_untrusted_mail(&email_block)
            )),
        ],
    };

    let resp = match runtime.complete_background(req).await {
        Ok(r) => r,
        Err(LlmError::Disabled | LlmError::PrivacyBlocked(_)) => return unsent(base),
        Err(error @ LlmError::CircuitOpen { .. }) => {
            runtime.record_background_failure(message_key, &fp, &error);
            return unsent(base);
        }
        Err(error) => {
            runtime.record_background_failure(message_key, &fp, &error);
            tracing::warn!(message = message_key, %error, "delivery LLM enrich failed; using heuristic");
            return sent(base);
        }
    };

    let parsed: LlmDelivery = match serde_json::from_str(extract_json(&resp.content)) {
        Ok(p) => p,
        Err(error) => {
            runtime.record_background_attempt(message_key, &fp, false);
            tracing::warn!(
                message = message_key,
                %error,
                chars = resp.content.len(),
                finish_reason = ?resp.finish_reason,
                "delivery LLM returned non-JSON; using heuristic"
            );
            return sent(base);
        }
    };
    runtime.record_background_attempt(message_key, &fp, true);

    if !parsed.is_parcel() {
        let keep_high_conf_create = base.decision == Decision::Create
            && (base.source == DetectionSource::Schema || base.confidence >= 0.88);
        if keep_high_conf_create {
            return sent(base);
        }
        return sent(DeliverySignal {
            decision: Decision::Reject,
            ..base
        });
    }

    sent(merge(
        base,
        parsed,
        &email_block,
        input.received_at,
        input.time_prefs,
    ))
}

fn merge(
    mut base: DeliverySignal,
    llm: LlmDelivery,
    text: &str,
    received_at: DateTime<Utc>,
    prefs: TimePrefs,
) -> DeliverySignal {
    let was_shortlisted = base.decision == Decision::ShortlistLlm;
    base.decision = Decision::Create;
    if was_shortlisted && base.source != DetectionSource::Schema {
        base.source = DetectionSource::Llm;
    }
    base.confidence = base.confidence.max(llm.confidence.clamp(0.0, 1.0));

    if base.carrier.is_none() {
        base.carrier = llm
            .carrier
            .filter(|c| !c.trim().is_empty())
            .map(|c| crate::data::normalize_carrier(&c));
    }

    if base.tracking_numbers.is_empty() {
        let carrier_hint = base.carrier.as_deref();
        let mut validated = Vec::new();
        for raw in llm
            .tracking_numbers
            .iter()
            .map(String::as_str)
            .chain(llm.tracking_number.as_deref())
        {
            if let Some(vt) = tracking::validate_single(raw, carrier_hint) {
                if !validated
                    .iter()
                    .any(|e: &tracking::ValidatedTracking| e.number == vt.number)
                {
                    validated.push(vt);
                }
            }
        }
        if !validated.is_empty() {
            base.tracking_numbers = validated;
        }
    }

    if base.stage.is_none() || base.stage_uncertain {
        if let Some(parsed_stage) = llm.status.as_deref().and_then(DeliveryStatus::parse) {
            base.stage = Some(parsed_stage);
            base.stage_uncertain = false;
        }
    }
    if base.tracking_url.is_none() {
        base.tracking_url = llm.tracking_url.filter(|s| !s.trim().is_empty());
    }
    if base.order_number.is_none() {
        base.order_number = llm.order_number.filter(|s| !s.trim().is_empty());
    }
    if base.merchant.is_none() {
        base.merchant = llm.merchant.filter(|s| !s.trim().is_empty());
    }
    let when = |words: Option<&str>| resolve_when(words, text, received_at, prefs);
    if base.eta_from.is_none() {
        base.eta_from = when(llm.eta_from.as_deref())
            .filter(|from| base.eta_until.is_none_or(|until| *from <= until));
    }
    if base.eta_until.is_none() {
        base.eta_until = when(llm.eta_until.as_deref())
            .filter(|until| base.eta_from.is_none_or(|from| *until >= from));
    }
    if base.items.is_empty() {
        base.items = llm
            .items
            .into_iter()
            .filter(|i| !i.name.trim().is_empty())
            .take(5)
            .map(|i| DeliveryItem {
                name: i.name.trim().to_string(),
                quantity: i.quantity,
            })
            .collect();
        base.needs_item_enrichment = false;
    }

    if base.dedup_key.is_none() {
        base.dedup_key = crate::compute_dedup_key_with_shipment(
            base.primary_tracking_number().as_deref(),
            base.merchant.as_deref().or(base.carrier.as_deref()),
            base.order_number.as_deref(),
            base.shipment_id.as_deref(),
        );
    }
    base
}

fn resolve_when(
    words: Option<&str>,
    text: &str,
    received_at: DateTime<Utc>,
    prefs: TimePrefs,
) -> Option<DateTime<Utc>> {
    let words = words?;
    due_words(text, words, &received_at.with_timezone(&Local), &prefs)?
        .resolution
        .map(|resolution| resolution.at)
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        s.chars().take(max).collect()
    }
}

fn extract_json(content: &str) -> &str {
    let trimmed = content.trim();
    let start = trimmed.find('{');
    let end = trimmed.rfind('}');
    match (start, end) {
        (Some(s), Some(e)) if e >= s => &trimmed[s..=e],
        _ => trimmed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{NaiveDate, TimeZone};

    #[tokio::test]
    async fn enrich_prompt_wraps_email_and_guards_system() {
        use mxr_llm::{CompletionResponse, LlmCapabilities, LlmFeature, LlmProvider, LlmRuntime};
        use std::sync::{Arc, Mutex};

        #[derive(Default)]
        struct Capture {
            msgs: Mutex<Vec<ChatMessage>>,
        }
        #[async_trait::async_trait]
        impl LlmProvider for Capture {
            async fn complete(
                &self,
                req: CompletionRequest,
            ) -> Result<CompletionResponse, LlmError> {
                *self.msgs.lock().expect("msgs lock") = req.messages.clone();
                Ok(CompletionResponse {
                    content: r#"{"kind": "other"}"#.into(),
                    model: "stub".into(),
                    finish_reason: Some("stop".into()),
                })
            }
            fn capabilities(&self) -> LlmCapabilities {
                LlmCapabilities {
                    context_window: 8192,
                    supports_streaming: false,
                }
            }
            fn model_name(&self) -> &str {
                "stub"
            }
        }

        let cap = Arc::new(Capture::default());
        let runtime = Arc::new(LlmRuntime::new(cap.clone() as Arc<dyn LlmProvider>));
        let feature = runtime.for_feature(LlmFeature::DeliveryExtraction);
        let input = LlmInput {
            from_name: "Shop",
            from_domain: "shop.example",
            subject: "Your order",
            body_text: "PACKAGE-BODY-MARKER shipped today",
            received_at: sent(),
            time_prefs: TimePrefs::default(),
        };

        let _ = enrich(&feature, "msg-1", false, &input, base_signal()).await;

        let msgs = cap.msgs.lock().expect("msgs lock");
        assert!(msgs[0].content.contains(mxr_llm::UNTRUSTED_MAIL_GUARD));
        let user = &msgs[1].content;
        let begin = user
            .find(mxr_llm::UNTRUSTED_MAIL_BEGIN)
            .expect("begin marker present");
        let end = user
            .find(mxr_llm::UNTRUSTED_MAIL_END)
            .expect("end marker present");
        let body = user
            .find("PACKAGE-BODY-MARKER")
            .expect("email body present");
        assert!(begin < body && body < end);
    }

    fn sent() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2024, 5, 6, 10, 0, 0).unwrap()
    }

    fn local_date(at: DateTime<Utc>) -> NaiveDate {
        at.with_timezone(&Local).date_naive()
    }

    fn llm_when(eta_from: Option<&str>, eta_until: Option<&str>) -> LlmDelivery {
        LlmDelivery {
            kind: Some(FactKind::Parcel),
            is_shipment_related: None,
            status: None,
            merchant: None,
            carrier: None,
            tracking_number: None,
            tracking_numbers: vec![],
            tracking_url: None,
            order_number: None,
            items: vec![],
            eta_from: eta_from.map(str::to_string),
            eta_until: eta_until.map(str::to_string),
            evidence_quote: None,
            confidence: 0.8,
        }
    }

    #[test]
    fn eta_words_the_email_says_resolve_against_the_email_date() {
        let old = Utc.with_ymd_and_hms(2024, 3, 5, 10, 0, 0).unwrap();
        let merged = merge(
            base_signal(),
            llm_when(Some("arriving Thursday"), None),
            "Your parcel is arriving Thursday.",
            old,
            TimePrefs::default(),
        );
        assert_eq!(
            local_date(merged.eta_from.expect("resolved")),
            NaiveDate::from_ymd_opt(2024, 3, 7).expect("valid date")
        );
        assert_eq!(merged.eta_until, None);
    }

    #[test]
    fn a_window_that_already_began_does_not_start_after_it_ends() {
        let local = |hour, minute| {
            Local
                .with_ymd_and_hms(2024, 3, 5, hour, minute, 0)
                .single()
                .expect("a valid moment")
                .with_timezone(&Utc)
        };
        let until = local(22, 0);
        let window = |sent| {
            let base = DeliverySignal {
                eta_until: Some(until),
                ..base_signal()
            };
            let merged = merge(
                base,
                llm_when(Some("5 pm"), Some("10 pm")),
                "Arriving today 5 pm - 10 pm",
                sent,
                TimePrefs::default(),
            );
            (merged.eta_from, merged.eta_until)
        };
        assert_eq!(window(local(13, 39)), (Some(local(17, 0)), Some(until)));
        assert_eq!(window(local(17, 8)), (None, Some(until)));
    }

    fn base_signal() -> DeliverySignal {
        DeliverySignal {
            decision: Decision::ShortlistLlm,
            confidence: 0.6,
            source: DetectionSource::Heuristic,
            stage: None,
            carrier: None,
            tracking_numbers: vec![],
            tracking_url: None,
            order_number: None,
            shipment_id: None,
            merchant: Some("Acme".into()),
            eta_from: None,
            eta_until: None,
            items: vec![],
            dedup_key: None,
            post_delivery_noise: false,
            stage_uncertain: false,
            needs_item_enrichment: false,
            matched_signals: vec![],
        }
    }

    #[test]
    fn merge_drops_hallucinated_tracking_number_and_accepts_uk_courier_formats() {
        let llm = LlmDelivery {
            kind: Some(FactKind::Parcel),
            is_shipment_related: None,
            status: Some("in_transit".into()),
            merchant: None,
            carrier: Some("Evri".into()),
            tracking_number: None,
            tracking_numbers: vec!["not-a-real-number-123".into(), "H00A1B1234567890".into()],
            tracking_url: None,
            order_number: Some("A-9".into()),
            items: vec![LlmItem {
                name: "Blue Kettle".into(),
                quantity: Some(1),
            }],
            eta_from: None,
            eta_until: None,
            evidence_quote: None,
            confidence: 0.8,
        };
        let merged = merge(base_signal(), llm, "", sent(), TimePrefs::default());
        assert_eq!(
            merged.primary_tracking_number().as_deref(),
            Some("H00A1B1234567890")
        );
        assert_eq!(merged.items.len(), 1);
        assert_eq!(merged.items[0].name, "Blue Kettle");
    }

    #[test]
    fn merge_refines_uncertain_stage_and_keeps_existing_dedup_key() {
        let mut base = base_signal();
        base.decision = Decision::Create;
        base.stage = Some(DeliveryStatus::OutForDelivery);
        base.stage_uncertain = true;
        base.dedup_key = Some("1Z999".into());
        let llm = LlmDelivery {
            status: Some("info_received".into()),
            ..llm_when(None, None)
        };
        let merged = merge(base, llm, "", sent(), TimePrefs::default());
        assert_eq!(merged.stage, Some(DeliveryStatus::InfoReceived));
        assert!(!merged.stage_uncertain);
        assert_eq!(merged.dedup_key.as_deref(), Some("1Z999"));
    }

    #[tokio::test]
    async fn failed_message_is_not_resent_until_forced() {
        use mxr_llm::{CompletionResponse, LlmCapabilities, LlmFeature, LlmProvider, LlmRuntime};
        use std::sync::atomic::{AtomicU32, Ordering};
        use std::sync::Arc;

        #[derive(Default)]
        struct NotJson {
            calls: AtomicU32,
        }
        #[async_trait::async_trait]
        impl LlmProvider for NotJson {
            async fn complete(
                &self,
                _req: CompletionRequest,
            ) -> std::result::Result<CompletionResponse, LlmError> {
                self.calls.fetch_add(1, Ordering::SeqCst);
                Ok(CompletionResponse {
                    content: "Sorry, I can't tell.".into(),
                    model: "stub".into(),
                    finish_reason: Some("stop".into()),
                })
            }
            fn capabilities(&self) -> LlmCapabilities {
                LlmCapabilities {
                    context_window: 8192,
                    supports_streaming: false,
                }
            }
            fn model_name(&self) -> &str {
                "stub"
            }
        }

        let provider = Arc::new(NotJson::default());
        let runtime = Arc::new(LlmRuntime::new(provider.clone() as Arc<dyn LlmProvider>));
        let feature = runtime.for_feature(LlmFeature::DeliveryExtraction);
        let input = LlmInput {
            from_name: "Shop",
            from_domain: "shop.example",
            subject: "Your order",
            body_text: "shipped today",
            received_at: sent(),
            time_prefs: TimePrefs::default(),
        };

        for _ in 0..3 {
            let signal = enrich(&feature, "msg-1", false, &input, base_signal())
                .await
                .signal;
            assert_eq!(signal.decision, Decision::ShortlistLlm);
        }
        assert_eq!(provider.calls.load(Ordering::SeqCst), 1);

        let _ = enrich(&feature, "msg-2", false, &input, base_signal()).await;
        let _ = enrich(&feature, "msg-1", true, &input, base_signal()).await;
        assert_eq!(provider.calls.load(Ordering::SeqCst), 3);
    }
}
