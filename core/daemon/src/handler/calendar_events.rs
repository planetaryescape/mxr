use super::error::{HandlerError, HandlerResult};
use crate::state::AppState;
use chrono::{DateTime, Duration, Utc};
use mail_events::{assess_event, render_event_ics, Email, EventKind, EventStage, IcsExportInput};
use mxr_core::id::{AccountId, MessageId};
use mxr_core::types::{CalendarMetadata, Envelope, MessageBody};
use mxr_llm::{
    guarded_system_prompt, wrap_untrusted_mail, ChatMessage, CompletionRequest, LlmFeature,
};
use mxr_protocol::{CalendarEventData, ResponseData};
use mxr_store::CalendarEventRecord;
use serde::Deserialize;

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

pub(crate) const CALENDAR_EVENTS_POLICY_VERSION: &str = "cal-ev-v1";
const SCAN_WINDOW_DAYS: i64 = 30;
const SCAN_BATCH: u32 = 32;
const MAX_SCANNED_CACHE: usize = 65_536;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct CalendarEnrichOutcome {
    pub processed: usize,
    pub found: usize,
    pub has_more_due: bool,
}

type ScannedNonEvents = HashMap<AccountId, HashMap<MessageId, (i64, i64)>>;

static SCANNED_NON_EVENTS: OnceLock<Mutex<ScannedNonEvents>> = OnceLock::new();

fn scanned_cache() -> &'static Mutex<ScannedNonEvents> {
    SCANNED_NON_EVENTS.get_or_init(|| Mutex::new(HashMap::new()))
}

pub(crate) async fn enrich_account(
    state: &AppState,
    account: &AccountId,
    now: DateTime<Utc>,
) -> Result<CalendarEnrichOutcome, String> {
    let since = now - Duration::days(SCAN_WINDOW_DAYS);
    let page_size = SCAN_BATCH * 4;
    let mut offset = 0u32;
    let mut found = 0usize;
    let mut processed = 0usize;
    let mut has_more_due = false;

    loop {
        let candidates = state
            .store
            .list_recent_calendar_candidate_ids(account, since, page_size, offset)
            .await
            .map_err(|e| e.to_string())?;
        let page_len = candidates.len();
        if page_len == 0 {
            break;
        }
        let mut remaining_in_page = 0u32;
        for (idx, (message_id, invite_rev, existing_provisional_fp)) in
            candidates.into_iter().enumerate()
        {
            if processed >= SCAN_BATCH as usize {
                has_more_due = true;
                break;
            }
            let already_checked = scanned_cache()
                .lock()
                .ok()
                .and_then(|map| {
                    map.get(account)
                        .and_then(|entries| entries.get(&message_id).copied())
                })
                .is_some_and(|(cached_rev, _)| cached_rev == invite_rev);
            if already_checked {
                remaining_in_page += 1;
                continue;
            }
            let Some(envelope) = state
                .store
                .get_envelope(&message_id)
                .await
                .map_err(|e| e.to_string())?
            else {
                remaining_in_page += 1;
                continue;
            };
            let Some(body) = state
                .store
                .get_body(&message_id)
                .await
                .map_err(|e| e.to_string())?
            else {
                remaining_in_page += 1;
                continue;
            };
            let is_live = (now - envelope.date) <= Duration::hours(24)
                && state
                    .store
                    .message_arrived_live(&message_id)
                    .await
                    .map_err(|e| e.to_string())?;
            if let Some(existing_fp) = existing_provisional_fp.as_deref() {
                if !is_live {
                    remaining_in_page += 1;
                    remember_skipped(
                        account,
                        message_id,
                        invite_rev,
                        envelope.date.timestamp(),
                        since.timestamp(),
                    );
                    continue;
                }
                let runtime = state.llm.for_feature(LlmFeature::Commitments);
                let pinned = runtime.pin();
                if !pinned.is_configured() || pinned.blocked_reason().is_some() {
                    remaining_in_page += 1;
                    continue;
                }
                let attempt_key = format!("calendar_event:v1:{message_id}");
                if !runtime.background_attempt_due(&attempt_key, existing_fp) {
                    remaining_in_page += 1;
                    continue;
                }
            }
            processed += 1;
            match classify_and_persist_message(state, &envelope, &body, is_live).await? {
                Some(record) => {
                    found += 1;
                    if record.source_kind == "classified"
                        && record.starts_at_utc.is_none()
                        && record.model.is_none()
                    {
                        remaining_in_page += 1;
                    }
                }
                None => {
                    remaining_in_page += 1;
                    remember_skipped(
                        account,
                        message_id,
                        invite_rev,
                        envelope.date.timestamp(),
                        since.timestamp(),
                    );
                }
            }
            if processed >= SCAN_BATCH as usize && idx + 1 < page_len {
                has_more_due = true;
                break;
            }
        }
        if has_more_due || page_len < page_size as usize {
            break;
        }
        if processed >= SCAN_BATCH as usize {
            has_more_due = true;
            break;
        }
        offset = offset.saturating_add(remaining_in_page);
    }
    Ok(CalendarEnrichOutcome {
        processed,
        found,
        has_more_due,
    })
}

fn remember_skipped(
    account: &AccountId,
    message_id: MessageId,
    invite_rev: i64,
    message_ts: i64,
    since_ts: i64,
) {
    if let Ok(mut map) = scanned_cache().lock() {
        let entries = map.entry(account.clone()).or_default();
        if entries.len() >= MAX_SCANNED_CACHE {
            entries.retain(|_, (_, ts)| *ts >= since_ts);
        }
        entries.insert(message_id, (invite_rev, message_ts));
    }
}

const EXTRACT_SYSTEM_PROMPT: &str = "Extract factual calendar event details from one email. Never invent dates, times, or locations.\n\
Output STRICT JSON only with this exact schema:\n\
{\"is_event\":true|false,\"kind\":\"meeting|appointment|reservation|ticket_or_social|none\",\"stage\":\"proposed|invited|confirmed|updated|cancelled|reminder|rsvp_reply\"|null,\"title\":string|null,\"starts_at_iso\":string|null,\"ends_at_iso\":string|null,\"tzid\":string|null,\"all_day\":true|false,\"location_or_url\":string|null,\"organizer\":string|null,\"confirmation_ref\":string|null,\"needs_rsvp\":true|false}\n\
Use RFC 3339 timestamps for starts_at_iso and ends_at_iso when exact dates and times appear in the email; otherwise null.\n\
Return JSON only.";

#[derive(Debug, Deserialize)]
struct LlmEventFields {
    is_event: bool,
    kind: String,
    stage: Option<String>,
    title: Option<String>,
    starts_at_iso: Option<String>,
    ends_at_iso: Option<String>,
    tzid: Option<String>,
    #[serde(default)]
    all_day: bool,
    location_or_url: Option<String>,
    organizer: Option<String>,
    confirmation_ref: Option<String>,
    #[serde(default)]
    needs_rsvp: bool,
}

pub(crate) async fn classify_and_persist_message(
    state: &AppState,
    envelope: &Envelope,
    body: &MessageBody,
    is_live: bool,
) -> Result<Option<CalendarEventRecord>, String> {
    let invite = state
        .store
        .get_calendar_invite_for_message(&envelope.id)
        .await
        .map_err(|e| e.to_string())?;
    let ics_meta: Option<&CalendarMetadata> = invite
        .as_ref()
        .map(|r| &r.metadata)
        .or(body.metadata.calendar.as_ref());

    let sender = match envelope.from.name.as_deref() {
        Some(name) if !name.trim().is_empty() => {
            format!("{} <{}>", name.trim(), envelope.from.email)
        }
        _ => envelope.from.email.clone(),
    };
    let plain = mxr_reader::plain_text(body.text_plain.as_deref(), body.text_html.as_deref());
    let texts = [plain.as_str()];
    let has_unsubscribe = !matches!(
        envelope.unsubscribe,
        mxr_core::types::UnsubscribeMethod::None
    );

    let email = Email {
        sender: &sender,
        subject: &envelope.subject,
        texts: &texts,
        links: &[],
        html: body.text_html.as_deref(),
        has_unsubscribe,
        has_ics: ics_meta.is_some(),
        ics_method: ics_meta.and_then(|c| c.method.as_deref()),
        ics_status: ics_meta.and_then(|c| c.status.as_deref()),
    };

    let tier1 = assess_event(&email);
    let mut model_used: Option<String> = None;

    let Some(mut classified) = tier1.event else {
        return Ok(None);
    };

    let source_kind = if ics_meta.is_some() {
        "ics"
    } else if tier1.signs.contains(&"schema_org") {
        "schema_org"
    } else {
        "classified"
    };

    let mut all_day = ics_meta.is_some_and(|c| c.all_day);
    let mut starts_at_utc = ics_meta
        .and_then(mxr_core::calendar_time::calendar_start_utc)
        .or_else(|| {
            classified.starts_at_text.as_deref().and_then(|raw| {
                mxr_core::calendar_time::parse_ics_datetime(
                    raw,
                    classified.timezone_text.as_deref(),
                    None,
                )
                .map(|(at, parsed_all_day)| {
                    if parsed_all_day {
                        all_day = true;
                    }
                    at
                })
            })
        });
    let mut ends_at_utc = ics_meta
        .and_then(mxr_core::calendar_time::calendar_end_utc)
        .or_else(|| {
            classified.ends_at_text.as_deref().and_then(|raw| {
                mxr_core::calendar_time::parse_ics_datetime(
                    raw,
                    classified.timezone_text.as_deref(),
                    None,
                )
                .map(|(at, _)| at)
            })
        });
    let mut tzid = ics_meta
        .and_then(|c| c.tzid.clone())
        .or_else(|| classified.timezone_text.clone());

    let fp = mxr_store::assessment_fingerprint(&format!(
        "{CALENDAR_EVENTS_POLICY_VERSION}|{}|{}|{}|{}",
        envelope.id,
        envelope.subject,
        classified.kind.as_str(),
        classified.stage.as_str()
    ));

    if is_live && source_kind == "classified" && starts_at_utc.is_none() {
        if let Some((llm_fields, llm_model)) =
            extract_fields_with_llm(state, envelope, &plain, &fp).await
        {
            model_used = Some(llm_model);
            if !llm_fields.is_event || EventKind::parse(&llm_fields.kind) == Some(EventKind::None) {
                let _ = state
                    .store
                    .delete_calendar_event(&envelope.account_id, &envelope.id)
                    .await;
                return Ok(None);
            }
            if let Some(kind) = EventKind::parse(&llm_fields.kind) {
                classified.kind = kind;
            }
            if let Some(stage) = llm_fields.stage.as_deref().and_then(EventStage::parse) {
                classified.stage = stage;
            }
            if let Some(title) = llm_fields.title.filter(|t| !t.trim().is_empty()) {
                classified.title = Some(title);
            }
            if let Some(parsed_start) = llm_fields
                .starts_at_iso
                .as_deref()
                .and_then(|raw| DateTime::parse_from_rfc3339(raw).ok())
                .map(|at| at.with_timezone(&Utc))
            {
                starts_at_utc = Some(parsed_start);
            }
            if let Some(parsed_end) = llm_fields
                .ends_at_iso
                .as_deref()
                .and_then(|raw| DateTime::parse_from_rfc3339(raw).ok())
                .map(|at| at.with_timezone(&Utc))
            {
                ends_at_utc = Some(parsed_end);
            }
            if llm_fields.tzid.is_some() {
                tzid = llm_fields.tzid;
            }
            all_day = llm_fields.all_day;
            if llm_fields.location_or_url.is_some() {
                classified.location_or_url = llm_fields.location_or_url;
            }
            if llm_fields.organizer.is_some() {
                classified.organizer = llm_fields.organizer;
            }
            if llm_fields.confirmation_ref.is_some() {
                classified.confirmation_ref = llm_fields.confirmation_ref;
            }
            classified.needs_rsvp = llm_fields.needs_rsvp;
        }
    }

    if let (Some(start), None) = (starts_at_utc, ends_at_utc) {
        ends_at_utc = Some(if all_day {
            start + Duration::days(1)
        } else {
            start + Duration::hours(1)
        });
    }

    let uid = ics_meta
        .and_then(|c| c.uid.clone())
        .filter(|u| !u.trim().is_empty())
        .unwrap_or_else(|| format!("mxr-event-{}@mxr.local", envelope.id));
    let title = ics_meta
        .and_then(|c| c.summary.clone())
        .filter(|s| !s.trim().is_empty())
        .or(classified.title)
        .unwrap_or_else(|| envelope.subject.clone());
    let location_or_url = ics_meta
        .and_then(|c| c.location.clone())
        .filter(|s| !s.trim().is_empty())
        .or(classified.location_or_url);
    let organizer = ics_meta
        .and_then(|c| c.organizer.as_ref().map(|o| o.email.clone()))
        .or(classified.organizer);
    let now = Utc::now().timestamp();

    let record = CalendarEventRecord {
        id: format!("cal-ev:{}", envelope.id),
        account_id: envelope.account_id.clone(),
        message_id: envelope.id.clone(),
        thread_id: envelope.thread_id.clone(),
        source_kind: source_kind.to_string(),
        event_kind: classified.kind.as_str().to_string(),
        stage: classified.stage.as_str().to_string(),
        title,
        starts_at_utc,
        ends_at_utc,
        starts_at_text: classified.starts_at_text,
        ends_at_text: classified.ends_at_text,
        tzid,
        all_day,
        location_or_url,
        organizer,
        confirmation_ref: classified.confirmation_ref,
        needs_rsvp: classified.needs_rsvp,
        confidence: f64::from(classified.odds),
        uid,
        input_fingerprint: fp,
        model: model_used,
        caldav_href: None,
        caldav_etag: None,
        created_at: now,
        updated_at: now,
    };

    state
        .store
        .upsert_calendar_event(&record)
        .await
        .map_err(|e| e.to_string())?;

    Ok(Some(record))
}

async fn extract_fields_with_llm(
    state: &AppState,
    envelope: &Envelope,
    body_text: &str,
    fingerprint: &str,
) -> Option<(LlmEventFields, String)> {
    let runtime = state.llm.for_feature(LlmFeature::Commitments);
    let pinned = runtime.pin();
    if !pinned.is_configured() || pinned.blocked_reason().is_some() {
        return None;
    }
    let attempt_key = format!("calendar_event:v1:{}", envelope.id);
    if !runtime.background_attempt_due(&attempt_key, fingerprint) {
        return None;
    }
    let truncated_body: String = body_text.chars().take(2000).collect();
    let user_text = format!(
        "Received: {}\nFrom: {} <{}>\nSubject: {}\n\n{}",
        envelope.date.to_rfc3339(),
        envelope.from.name.as_deref().unwrap_or(""),
        envelope.from.email,
        envelope.subject,
        truncated_body
    );
    let req = CompletionRequest {
        messages: vec![
            ChatMessage::system(guarded_system_prompt(EXTRACT_SYSTEM_PROMPT)),
            ChatMessage::user(format!(
                "{}\n\nReturn JSON only.",
                wrap_untrusted_mail(&user_text)
            )),
        ],
        max_tokens: Some(320),
        temperature: Some(0.0),
    };
    match runtime.complete_background(req).await {
        Ok(resp) => {
            let trimmed = resp
                .content
                .trim()
                .trim_start_matches("```json")
                .trim_start_matches("```")
                .trim_end_matches("```")
                .trim();
            match serde_json::from_str::<LlmEventFields>(trimmed) {
                Ok(parsed) => {
                    runtime.record_background_attempt(&attempt_key, fingerprint, true);
                    Some((parsed, resp.model))
                }
                Err(_) => {
                    runtime.record_background_attempt(&attempt_key, fingerprint, false);
                    None
                }
            }
        }
        Err(error) => {
            runtime.record_background_failure(&attempt_key, fingerprint, &error);
            None
        }
    }
}

pub(crate) async fn export_message_ics(
    state: &AppState,
    message_id: &MessageId,
) -> Result<(String, String), HandlerError> {
    if let Some(invite) = state
        .store
        .get_calendar_invite_for_message(message_id)
        .await?
    {
        if let Some(raw_ics) = invite.metadata.raw_ics.filter(|s| !s.trim().is_empty()) {
            let filename = ics_filename(invite.metadata.summary.as_deref().unwrap_or("event"));
            return Ok((raw_ics, filename));
        }
    }
    let event = state
        .store
        .get_calendar_event_for_message(message_id)
        .await?
        .ok_or_else(|| {
            HandlerError::NotFound(format!("Calendar event not found for message {message_id}"))
        })?;
    let starts_at = event.starts_at_utc.ok_or_else(|| {
        HandlerError::InvalidRequest("Calendar event has no resolved start timestamp".to_string())
    })?;
    let ends_at = event.ends_at_utc.unwrap_or_else(|| {
        if event.all_day {
            starts_at + Duration::days(1)
        } else {
            starts_at + Duration::hours(1)
        }
    });
    let status = match event.stage.as_str() {
        "cancelled" => Some("CANCELLED"),
        "proposed" | "invited" => Some("TENTATIVE"),
        _ => Some("CONFIRMED"),
    };
    let (location, url) = match event.location_or_url.as_deref() {
        Some(v) if v.starts_with("http://") || v.starts_with("https://") => (None, Some(v)),
        other => (other, None),
    };
    let ics = render_event_ics(
        &IcsExportInput {
            uid: &event.uid,
            summary: &event.title,
            starts_at,
            ends_at,
            all_day: event.all_day,
            location,
            description: event.confirmation_ref.as_deref(),
            url,
            organizer_email: None,
            organizer_name: event.organizer.as_deref(),
            status,
        },
        Utc::now(),
    );
    Ok((ics, ics_filename(&event.title)))
}

fn ics_filename(title: &str) -> String {
    let mut slug = String::new();
    let mut last_dash = false;
    for ch in title.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            last_dash = false;
        } else if !last_dash && !slug.is_empty() {
            slug.push('-');
            last_dash = true;
        }
        if slug.len() >= 48 {
            break;
        }
    }
    let trimmed = slug.trim_matches('-');
    if trimmed.is_empty() {
        "event.ics".to_string()
    } else {
        format!("{trimmed}.ics")
    }
}

fn record_to_data(record: CalendarEventRecord) -> CalendarEventData {
    CalendarEventData {
        id: record.id,
        account_id: record.account_id,
        message_id: record.message_id,
        thread_id: record.thread_id,
        source_kind: record.source_kind,
        event_kind: record.event_kind,
        stage: record.stage,
        title: record.title,
        starts_at_utc: record.starts_at_utc.map(|t| t.timestamp()),
        ends_at_utc: record.ends_at_utc.map(|t| t.timestamp()),
        starts_at_text: record.starts_at_text,
        ends_at_text: record.ends_at_text,
        tzid: record.tzid,
        all_day: record.all_day,
        location_or_url: record.location_or_url,
        organizer: record.organizer,
        confirmation_ref: record.confirmation_ref,
        needs_rsvp: record.needs_rsvp,
        confidence: record.confidence,
        uid: record.uid,
        caldav_href: record.caldav_href,
        caldav_etag: record.caldav_etag,
        created_at: record.created_at,
        updated_at: record.updated_at,
    }
}

pub(crate) async fn list_events(
    state: &AppState,
    account_id: Option<&AccountId>,
    limit: u32,
    since_utc: Option<i64>,
) -> HandlerResult {
    let clamped = limit.clamp(1, 500);
    let since = since_utc.and_then(|s| DateTime::from_timestamp(s, 0));
    let records = state
        .store
        .list_calendar_events(clamped, account_id, since)
        .await?;
    Ok(ResponseData::CalendarEvents {
        events: records.into_iter().map(record_to_data).collect(),
    })
}

pub(crate) async fn export_ics(state: &AppState, message_id: &MessageId) -> HandlerResult {
    let (ics, filename) = export_message_ics(state, message_id).await?;
    Ok(ResponseData::CalendarIcs { ics, filename })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn classifies_non_ics_schema_reservation_and_exports_valid_ics() {
        let state = AppState::in_memory().await.unwrap();
        let account_id = state.default_account_id();
        let envelope = crate::test_fixtures::TestEnvelopeBuilder::new()
            .account_id(account_id)
            .provider_id("cal-ev-schema-1")
            .subject("Your British Airways flight confirmation")
            .sender_address("British Airways", "noreply@britishairways.com")
            .build();
        state.store.upsert_envelope(&envelope).await.unwrap();
        let html = r#"<script type="application/ld+json">{"@type":"FlightReservation","reservationNumber":"K7QX2M","reservationStatus":"https://schema.org/ReservationConfirmed","reservationFor":{"@type":"Flight","flightNumber":"BA287","airline":{"name":"British Airways"},"departureAirport":{"iataCode":"LHR"},"arrivalAirport":{"iataCode":"LIS"},"departureTime":"2026-06-12T07:40:00Z","arrivalTime":"2026-06-12T10:25:00Z"}}</script>"#;
        let body = MessageBody {
            message_id: envelope.id.clone(),
            text_plain: Some("Flight BA287 LHR to LIS".into()),
            text_html: Some(html.into()),
            attachments: Vec::new(),
            fetched_at: Utc::now(),
            metadata: Default::default(),
        };
        state.store.insert_body(&body).await.unwrap();

        let rec = classify_and_persist_message(&state, &envelope, &body, false)
            .await
            .unwrap()
            .expect("expected schema.org flight event");
        assert_eq!(rec.source_kind, "schema_org");
        assert_eq!(rec.event_kind, "reservation");
        assert_eq!(rec.stage, "confirmed");
        assert_eq!(rec.confirmation_ref.as_deref(), Some("K7QX2M"));

        let (ics, filename) = export_message_ics(&state, &envelope.id).await.unwrap();
        assert_eq!(filename, "lhr-lis-ba287.ics");
        assert!(ics.contains("BEGIN:VCALENDAR\r\n"));
        assert!(ics.contains("SUMMARY:LHR -> LIS BA287\r\n"));
        assert!(ics.contains("DTSTART:20260612T074000Z\r\n"));
    }
}
