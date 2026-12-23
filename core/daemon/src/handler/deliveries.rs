use super::arrival_placement::modes_changed;
use super::desk::self_matcher;
use super::HandlerResult;
use crate::state::AppState;
use chrono::{DateTime, Duration, Utc};
use mail_signs::page_text;
use mxr_core::id::{AccountId, AttachmentId, DeliveryId, MessageId};
use mxr_core::types::{
    AttachmentDisposition, AttachmentMeta, Envelope, MessageBody, MessageDirection, MessageFlags,
    UnsubscribeMethod,
};
use mxr_deliveries::dismissal::{matches_dismissal, normalize_subject_template, shape_bits};
use mxr_deliveries::lifecycle::ApplyOutcome;
use mxr_deliveries::{detect, extract, lifecycle, Decision, DetectInput, DetectionSource};
use mxr_llm::{BackfillHeldJob, LlmFeature};
use mxr_protocol::{DeliveryData, DeliveryItemData, DeliveryScanSummary, ResponseData};
use mxr_reader::{clean, ReaderConfig};
use mxr_store::{Delivery, DeliveryDismissalProfile, DeliveryListFilter};
use std::collections::HashSet;

const PARCEL_TEXT_MAX: usize = 32_000;
const SYNC_ATTACHMENT_PREFETCH_LIMIT: u32 = 4;
const TICK_ATTACHMENT_PREFETCH_LIMIT: u32 = 6;
const ATTACHMENT_PREFETCH_WINDOW_DAYS: i64 = 90;
const MAX_ATTACHMENT_FILES: usize = 4;
const MAX_ATTACHMENT_TEXT_BYTES: usize = 32 * 1024;
const DELIVERY_PREFETCH_BACKOFF_MINUTES: i64 = 30;
const DELIVERY_PREFETCH_BACKOFF_MAX_ENTRIES: usize = 256;
const DELIVERY_PREFETCH_EXTRA_FETCH_CAP: u32 = 32;

pub(crate) async fn prefetch_delivery_attachments(
    state: &AppState,
    message_ids: Option<&[MessageId]>,
    now: DateTime<Utc>,
) -> Vec<MessageId> {
    let config = state.config_snapshot();
    if !config.deliveries_enabled() || !config.records.pdf_prefetch {
        return Vec::new();
    }
    let budget = config.records.pdf_budget_mb.saturating_mul(1024 * 1024);
    let max_file = config.records.pdf_max_file_mb.saturating_mul(1024 * 1024);
    let limit = if message_ids.is_some() {
        SYNC_ATTACHMENT_PREFETCH_LIMIT
    } else {
        TICK_ATTACHMENT_PREFETCH_LIMIT
    };
    prefetch_delivery_attachments_within(state, message_ids, now, budget, max_file, limit).await
}

pub(crate) async fn prefetch_delivery_attachments_within(
    state: &AppState,
    message_ids: Option<&[MessageId]>,
    now: DateTime<Utc>,
    budget: u64,
    max_file: u64,
    limit: u32,
) -> Vec<MessageId> {
    let _prefetch_guard = state.attachment_prefetch.lock().await;
    let used = match state.store.cached_attachments_bytes().await {
        Ok(bytes) => u64::try_from(bytes).unwrap_or(0),
        Err(error) => {
            tracing::warn!(%error, "delivery attachment budget check failed");
            return Vec::new();
        }
    };
    let mut remaining = budget.saturating_sub(used);
    if remaining == 0 {
        return Vec::new();
    }
    let active_backoff = {
        let mut map = state.delivery_prefetch_backoff.lock();
        map.retain(|_, until| *until > now);
        u32::try_from(map.len()).unwrap_or(u32::MAX)
    };
    let query_limit = limit.saturating_add(active_backoff.min(DELIVERY_PREFETCH_EXTRA_FETCH_CAP));
    let since = now - Duration::days(ATTACHMENT_PREFETCH_WINDOW_DAYS);
    let wanted = match state
        .store
        .delivery_attachments_to_fetch(
            message_ids,
            since,
            i64::try_from(max_file).unwrap_or(i64::MAX),
            query_limit,
        )
        .await
    {
        Ok(wanted) => wanted,
        Err(error) => {
            tracing::warn!(%error, "delivery attachment prefetch lookup failed");
            return Vec::new();
        }
    };
    let mut fetched = Vec::new();
    let mut attempted = 0u32;
    for item in wanted {
        if attempted >= limit || remaining == 0 {
            break;
        }
        let in_backoff = state
            .delivery_prefetch_backoff
            .lock()
            .get(&item.attachment_id)
            .is_some_and(|until| *until > now);
        if in_backoff {
            continue;
        }
        let declared = u64::try_from(item.size_bytes).unwrap_or(0);
        if declared > remaining {
            continue;
        }
        let Ok(attachment_id) = item.attachment_id.parse::<AttachmentId>() else {
            continue;
        };
        attempted = attempted.saturating_add(1);
        let cap = remaining.min(max_file);
        match super::materialize_attachment_capped(
            state,
            &item.message_id,
            &attachment_id,
            Some(cap),
        )
        .await
        {
            Ok(super::Materialized::Written { bytes, .. }) => {
                state
                    .delivery_prefetch_backoff
                    .lock()
                    .remove(&item.attachment_id);
                remaining = remaining.saturating_sub(bytes);
                if !fetched.contains(&item.message_id) {
                    fetched.push(item.message_id);
                }
            }
            Ok(super::Materialized::TooLarge { bytes }) => {
                state
                    .delivery_prefetch_backoff
                    .lock()
                    .remove(&item.attachment_id);
                if let Err(error) = state
                    .store
                    .set_attachment_size(
                        &item.attachment_id,
                        i64::try_from(bytes).unwrap_or(i64::MAX),
                    )
                    .await
                {
                    tracing::warn!(%error, "recording a delivery attachment's real size failed");
                }
            }
            Err(error) => {
                let mut map = state.delivery_prefetch_backoff.lock();
                if map.len() >= DELIVERY_PREFETCH_BACKOFF_MAX_ENTRIES {
                    map.retain(|_, until| *until > now);
                    if map.len() >= DELIVERY_PREFETCH_BACKOFF_MAX_ENTRIES {
                        if let Some(oldest) = map
                            .iter()
                            .min_by_key(|(_, until)| **until)
                            .map(|(k, _)| k.clone())
                        {
                            map.remove(&oldest);
                        }
                    }
                }
                map.insert(
                    item.attachment_id.clone(),
                    now + Duration::minutes(DELIVERY_PREFETCH_BACKOFF_MINUTES),
                );
                tracing::debug!(message = %item.message_id, %error, "delivery attachment prefetch skipped");
            }
        }
    }
    if !fetched.is_empty() {
        if let Err(error) = state.semantic.enqueue_ingest_messages(&fetched).await {
            tracing::warn!(%error, "semantic reindex of prefetched delivery attachments failed to enqueue");
        }
        tracing::info!(
            attachments = fetched.len(),
            "prefetched candidate delivery attachments"
        );
    }
    fetched
}

pub(crate) async fn prefetch_and_rescan_attachments(state: &AppState, now: DateTime<Utc>) {
    let fetched = prefetch_delivery_attachments(state, None, now).await;
    if !fetched.is_empty() {
        let (_, changed) = scan_synced(state, &fetched, LlmScope::LiveOnly).await;
        for account_id in &changed {
            modes_changed(state, account_id);
        }
    }
}

async fn extract_delivery_attachments_async(body: Option<&MessageBody>) -> Vec<(String, String)> {
    let Some(body) = body else {
        return Vec::new();
    };
    let candidates: Vec<AttachmentMeta> = body
        .attachments
        .iter()
        .filter(|att| {
            att.local_path.is_some()
                && att.disposition != AttachmentDisposition::Inline
                && mxr_semantic::is_extractable_attachment(&att.filename, &att.mime_type)
        })
        .take(MAX_ATTACHMENT_FILES)
        .cloned()
        .collect();
    if candidates.is_empty() {
        return Vec::new();
    }
    tokio::task::spawn_blocking(move || extract_delivery_attachments(&candidates))
        .await
        .unwrap_or_default()
}

fn extract_delivery_attachments(candidates: &[AttachmentMeta]) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut total_bytes = 0usize;
    for attachment in candidates {
        let remaining = MAX_ATTACHMENT_TEXT_BYTES.saturating_sub(total_bytes);
        if remaining == 0 {
            break;
        }
        let Some(raw) = mxr_semantic::extract_attachment_text(attachment) else {
            continue;
        };
        let normalized = normalize_attachment_text(&raw);
        if normalized.is_empty() {
            continue;
        }
        if normalized.len() > remaining {
            let mut cut = remaining.min(normalized.len());
            while cut > 0 && !normalized.is_char_boundary(cut) {
                cut -= 1;
            }
            if cut > 0 {
                out.push((attachment.filename.clone(), normalized[..cut].to_string()));
            }
            break;
        }
        total_bytes += normalized.len();
        out.push((attachment.filename.clone(), normalized));
    }
    out
}

fn append_attachment_texts(mut cleaned: String, attachment_texts: &[(String, String)]) -> String {
    for (name, text) in attachment_texts {
        if !cleaned.is_empty() {
            cleaned.push_str("\n\n");
        }
        if !name.is_empty() {
            cleaned.push_str("Attachment (");
            cleaned.push_str(name);
            cleaned.push_str("):\n");
        }
        cleaned.push_str(text);
    }
    cleaned
}

fn normalize_attachment_text(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for raw_line in raw.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            if !out.is_empty() && !out.ends_with("\n\n") {
                out.push('\n');
            }
            continue;
        }
        let normalized = if trimmed.starts_with('|') && trimmed.ends_with('|') && trimmed.len() >= 2
        {
            let inner = &trimmed[1..trimmed.len() - 1];
            if inner
                .chars()
                .all(|ch| matches!(ch, '-' | ':' | '|' | ' ' | '\t'))
            {
                continue;
            }
            let cells: Vec<String> = inner
                .split('|')
                .map(|cell| cell.replace("**", "").replace("__", "").trim().to_string())
                .filter(|cell| !cell.is_empty())
                .collect();
            if cells.is_empty() {
                continue;
            }
            if cells.len() == 2 {
                format!("{}: {}", cells[0].trim_end_matches(':'), cells[1])
            } else {
                cells.join(" | ")
            }
        } else {
            trimmed
                .trim_start_matches('#')
                .replace("**", "")
                .replace("__", "")
                .trim()
                .to_string()
        };
        if normalized.is_empty() {
            continue;
        }
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(&normalized);
    }
    out.trim().to_string()
}

pub(super) async fn list_deliveries(
    state: &AppState,
    account_id: Option<&AccountId>,
    filter: Option<&str>,
) -> HandlerResult {
    let wanted = parse_filter(filter);
    let rows = state.store.list_deliveries(wanted).await?;
    let mut linked = state.store.all_delivery_message_ids().await?;
    let now = Utc::now();
    let deliveries = rows
        .into_iter()
        .filter(|row| account_id.is_none_or(|account_id| row.account_id == *account_id))
        .filter(|row| {
            wanted != DeliveryListFilter::Active
                || super::updates_digest::parcel_quiet_since(row).is_none_or(|quiet| quiet > now)
        })
        .map(|row| {
            let message_ids = linked.remove(&row.id).unwrap_or_default();
            DeliveryData {
                message_ids,
                ..to_data(row)
            }
        })
        .collect();
    Ok(ResponseData::Deliveries { deliveries })
}

pub(super) async fn get_delivery(state: &AppState, delivery_id: &DeliveryId) -> HandlerResult {
    let row = state
        .store
        .get_delivery(delivery_id)
        .await?
        .ok_or_else(|| "delivery not found".to_string())?;
    let mut data = to_data(row);
    data.message_ids = state.store.delivery_message_ids(delivery_id).await?;
    Ok(ResponseData::Delivery { delivery: data })
}

pub(super) async fn resolve_delivery(state: &AppState, delivery_id: &DeliveryId) -> HandlerResult {
    state
        .store
        .resolve_delivery(delivery_id, Utc::now())
        .await?;
    let row = state
        .store
        .get_delivery(delivery_id)
        .await?
        .ok_or_else(|| "delivery not found".to_string())?;
    Ok(ResponseData::Delivery {
        delivery: to_data(row),
    })
}

pub(super) async fn dismiss_delivery(state: &AppState, delivery_id: &DeliveryId) -> HandlerResult {
    let now = Utc::now();
    let existing = state.store.get_delivery(delivery_id).await?;
    if let Some(delivery) = existing {
        let message_ids = state.store.delivery_message_ids(delivery_id).await?;
        let mut profiles = Vec::new();
        for msg_id in message_ids.iter().take(4) {
            if let Ok(Some(env)) = state.store.get_envelope(msg_id).await {
                let body = state.store.get_body(msg_id).await.ok().flatten();
                let cleaned = clean(
                    body.as_ref().and_then(|b| b.text_plain.as_deref()),
                    body.as_ref().and_then(|b| b.text_html.as_deref()),
                    &ReaderConfig::default(),
                )
                .content;
                let html = body.as_ref().and_then(|b| b.text_html.as_deref());
                let page = html.map(|h| page_text(h, PARCEL_TEXT_MAX));
                let attachment_texts = extract_delivery_attachments_async(body.as_ref()).await;
                let cleaned = append_attachment_texts(cleaned, &attachment_texts);
                let mut texts: Vec<&str> = page
                    .as_deref()
                    .into_iter()
                    .chain(body.as_ref().and_then(|b| b.text_plain.as_deref()))
                    .collect();
                for (_, text) in &attachment_texts {
                    texts.push(text.as_str());
                }
                let from_domain = domain_of(&env.from.email);
                let input = DetectInput {
                    from_name: env.from.name.as_deref().unwrap_or(""),
                    from_domain: &from_domain,
                    subject: &env.subject,
                    body_text: &cleaned,
                    texts: &texts,
                    body_html: html,
                    link_count: env.link_count,
                    body_word_count: env.body_word_count,
                    has_unsubscribe: !matches!(env.unsubscribe, UnsubscribeMethod::None),
                    received_at: env.date,
                };
                let msg_signal = detect(&input);
                let bits = shape_bits(
                    &input,
                    !msg_signal.tracking_numbers.is_empty(),
                    msg_signal.order_number.is_some(),
                    msg_signal.source == DetectionSource::Schema,
                );
                profiles.push(DeliveryDismissalProfile {
                    id: format!("{}:{}", delivery.id.as_str(), msg_id.as_str()),
                    account_id: delivery.account_id.clone(),
                    delivery_id: Some(delivery.id.clone()),
                    sender_email: env.from.email.to_ascii_lowercase(),
                    sender_domain: from_domain,
                    subject_template: normalize_subject_template(&env.subject),
                    shape_bits: bits,
                    created_at: now,
                });
            }
        }
        state
            .store
            .dismiss_delivery_with_profiles(delivery_id, now, &profiles)
            .await?;
        modes_changed(state, &delivery.account_id);
    } else {
        state.store.dismiss_delivery(delivery_id, now).await?;
    }
    Ok(ResponseData::Ack)
}

pub(super) async fn reopen_delivery(state: &AppState, delivery_id: &DeliveryId) -> HandlerResult {
    if !state.store.reopen_delivery(delivery_id, Utc::now()).await? {
        return Err("nothing to reopen: this delivery was not dismissed or marked by hand".into());
    }
    if let Ok(Some(row)) = state.store.get_delivery(delivery_id).await {
        modes_changed(state, &row.account_id);
    }
    get_delivery(state, delivery_id).await
}

pub(super) async fn scan_deliveries(
    state: &AppState,
    account_id: Option<&AccountId>,
    since_days: Option<u32>,
    dry_run: bool,
) -> HandlerResult {
    let summary = scan_recent(state, account_id, since_days.unwrap_or(90), dry_run).await?;
    Ok(ResponseData::DeliveryScan { summary })
}

/// Scan newly synced mail. Only mail that arrived live goes to the model;
/// backfilled mail gets the heuristic alone until `mxr deliveries scan`.
pub(crate) async fn scan_messages(
    state: &AppState,
    message_ids: &[MessageId],
) -> DeliveryScanSummary {
    scan_synced(state, message_ids, LlmScope::LiveOnly).await.0
}

/// Scan again mail an endpoint outage put off. Each was already allowed to
/// reach the model, by arriving live or by an explicit scan. A parcel this
/// run writes reaches the open clients even though no arrival was placed,
/// so the modes are announced as changed.
pub(crate) async fn rescan_put_off(
    state: &AppState,
    message_ids: &[MessageId],
) -> DeliveryScanSummary {
    let (summary, changed) = scan_synced(state, message_ids, LlmScope::Any).await;
    for account_id in &changed {
        modes_changed(state, account_id);
    }
    summary
}

/// Which mail a scan may send to the model.
#[derive(Clone, Copy, PartialEq, Eq)]
enum LlmScope {
    LiveOnly,
    Any,
}

async fn scan_synced(
    state: &AppState,
    message_ids: &[MessageId],
    scope: LlmScope,
) -> (DeliveryScanSummary, HashSet<AccountId>) {
    let cfg = state.config_snapshot();
    let mut summary = DeliveryScanSummary::default();
    let mut changed = HashSet::new();
    if !cfg.deliveries.enabled || message_ids.is_empty() {
        return (summary, changed);
    }
    let llm_enabled = cfg.llm.enabled;
    for message_id in message_ids {
        match scan_one(state, message_id, llm_enabled, false, false, scope).await {
            Ok(outcome) => {
                if let Some(account_id) = outcome.changed_account.clone() {
                    changed.insert(account_id);
                }
                summary_add(&mut summary, outcome);
            }
            Err(error) => {
                tracing::warn!(message = %message_id, %error, "delivery scan failed");
            }
        }
    }
    (summary, changed)
}

async fn scan_recent(
    state: &AppState,
    account_id: Option<&AccountId>,
    since_days: u32,
    dry_run: bool,
) -> Result<DeliveryScanSummary, String> {
    let cfg = state.config_snapshot();
    let llm_enabled = cfg.llm.enabled;
    let since = Utc::now() - Duration::days(i64::from(since_days));
    let ids = state
        .store
        .list_message_ids_since(since, account_id)
        .await
        .map_err(|e| e.to_string())?;
    let mut summary = DeliveryScanSummary {
        dry_run,
        ..Default::default()
    };
    for message_id in ids.iter().rev() {
        match scan_one(state, message_id, llm_enabled, dry_run, true, LlmScope::Any).await {
            Ok(outcome) => summary_add(&mut summary, outcome),
            Err(error) => {
                tracing::warn!(message = %message_id, %error, "delivery backfill scan failed");
            }
        }
    }
    Ok(summary)
}

#[derive(Default)]
struct ScanOutcome {
    scanned: u32,
    created: u32,
    updated: u32,
    shortlisted: u32,
    model_calls: u32,
    changed_account: Option<AccountId>,
}

async fn scan_one(
    state: &AppState,
    message_id: &MessageId,
    llm_enabled: bool,
    dry_run: bool,
    force_llm: bool,
    scope: LlmScope,
) -> Result<ScanOutcome, String> {
    let mut outcome = ScanOutcome::default();
    let Some(envelope) = state
        .store
        .get_envelope(message_id)
        .await
        .map_err(|e| e.to_string())?
    else {
        return Ok(outcome);
    };
    outcome.scanned = 1;

    if envelope
        .flags
        .intersects(MessageFlags::SPAM | MessageFlags::TRASH)
        || sent_by_reader(state, &envelope).await?
    {
        return Ok(outcome);
    }

    let body = state
        .store
        .get_body(message_id)
        .await
        .map_err(|e| e.to_string())?;
    let cleaned = clean(
        body.as_ref().and_then(|b| b.text_plain.as_deref()),
        body.as_ref().and_then(|b| b.text_html.as_deref()),
        &ReaderConfig::default(),
    )
    .content;
    let from_domain = domain_of(&envelope.from.email);
    let from_name = envelope.from.name.as_deref().unwrap_or("");

    let html = body.as_ref().and_then(|b| b.text_html.as_deref());
    let page = html.map(|html| page_text(html, PARCEL_TEXT_MAX));
    let attachment_texts = extract_delivery_attachments_async(body.as_ref()).await;
    let cleaned = append_attachment_texts(cleaned, &attachment_texts);
    let mut texts: Vec<&str> = page
        .as_deref()
        .into_iter()
        .chain(body.as_ref().and_then(|b| b.text_plain.as_deref()))
        .collect();
    for (_, text) in &attachment_texts {
        texts.push(text.as_str());
    }
    let detect_input = DetectInput {
        from_name,
        from_domain: &from_domain,
        subject: &envelope.subject,
        body_text: &cleaned,
        texts: &texts,
        body_html: html,
        link_count: envelope.link_count,
        body_word_count: envelope.body_word_count,
        has_unsubscribe: !matches!(envelope.unsubscribe, UnsubscribeMethod::None),
        received_at: envelope.date,
    };
    let mut signal = detect(&detect_input);

    if signal.decision != Decision::Reject {
        let dismissals = state
            .store
            .list_delivery_dismissals_for_sender(&envelope.account_id, &envelope.from.email)
            .await
            .map_err(|e| e.to_string())?;
        if !dismissals.is_empty() {
            let tpl = normalize_subject_template(&envelope.subject);
            let bits = shape_bits(
                &detect_input,
                !signal.tracking_numbers.is_empty(),
                signal.order_number.is_some(),
                signal.source == DetectionSource::Schema,
            );
            if matches_dismissal(&dismissals, &envelope.from.email, &tpl, bits) {
                return Ok(outcome);
            }
        }
    }

    if signal.source != DetectionSource::Schema
        && (signal.decision == Decision::ShortlistLlm
            || (signal.decision == Decision::Create
                && (signal.stage_uncertain || signal.confidence < 0.92)))
    {
        let links: Vec<&str> = signal.tracking_url.as_deref().into_iter().collect();
        let attachments: Vec<&str> = body
            .as_ref()
            .map(|b| {
                b.attachments
                    .iter()
                    .filter(|a| {
                        a.disposition != mxr_core::types::AttachmentDisposition::Inline
                            && !a.filename.is_empty()
                    })
                    .map(|a| a.filename.as_str())
                    .collect()
            })
            .unwrap_or_default();
        if let Some(neural) = super::neural_parcel::refine(
            from_name,
            &envelope.from.email,
            &envelope.subject,
            &cleaned,
            &links,
            &attachments,
        )
        .await
        {
            if neural.is_parcel {
                signal.decision = Decision::Create;
                signal.confidence = signal.confidence.max(neural.parcel_prob);
                if signal.stage.is_none() || signal.stage_uncertain || neural.stage_prob >= 0.80 {
                    signal.stage = Some(neural.stage);
                    signal.stage_uncertain = false;
                }
            } else {
                signal.decision = Decision::Reject;
            }
        }
    }

    let wants_llm_enrich = signal.decision == Decision::ShortlistLlm
        || (signal.decision == Decision::Create
            && (signal.needs_item_enrichment || signal.stage_uncertain));

    if wants_llm_enrich {
        if dry_run {
            if signal.decision == Decision::ShortlistLlm {
                outcome.shortlisted = 1;
                outcome.model_calls = u32::from(llm_enabled);
                return Ok(outcome);
            }
            outcome.model_calls = u32::from(llm_enabled);
        } else {
            let held = llm_enabled
                && scope == LlmScope::LiveOnly
                && !state
                    .store
                    .message_arrived_live(message_id)
                    .await
                    .map_err(|e| e.to_string())?;
            if held {
                if signal.decision == Decision::ShortlistLlm {
                    state.llm.record_backfill_hold(
                        BackfillHeldJob::DeliveryExtraction,
                        &message_id.as_str(),
                    );
                }
            } else if llm_enabled {
                let runtime = state.llm.for_feature(LlmFeature::DeliveryExtraction);
                let enriched = extract::enrich(
                    &runtime,
                    &message_id.as_str(),
                    force_llm,
                    &extract::LlmInput {
                        from_name,
                        from_domain: &from_domain,
                        subject: &envelope.subject,
                        body_text: &cleaned,
                        received_at: envelope.date,
                        time_prefs: state.snooze_time_prefs(),
                    },
                    signal,
                )
                .await;
                signal = enriched.signal;
                outcome.model_calls = u32::from(enriched.sent);
            }
            if signal.decision == Decision::ShortlistLlm {
                signal.decision = Decision::Reject;
            }
        }
    }

    match signal.decision {
        Decision::Create => {
            if dry_run {
                match lifecycle::find_with_context(
                    &state.store,
                    &envelope.account_id,
                    &signal,
                    Some(&envelope.thread_id),
                    envelope.date,
                )
                .await
                .map_err(|e| e.to_string())?
                {
                    Some(found) if found.dismissed_at.is_some() => {}
                    Some(_) => outcome.updated = 1,
                    None => outcome.created = 1,
                }
            } else {
                match lifecycle::apply(
                    &state.store,
                    &envelope.account_id,
                    message_id,
                    Some(&envelope.thread_id),
                    &signal,
                    envelope.date,
                    Utc::now(),
                )
                .await
                .map_err(|e| e.to_string())?
                {
                    ApplyOutcome::Created(_) => {
                        outcome.created = 1;
                        outcome.changed_account = Some(envelope.account_id.clone());
                    }
                    ApplyOutcome::Updated(_) => {
                        outcome.updated = 1;
                        outcome.changed_account = Some(envelope.account_id.clone());
                    }
                    ApplyOutcome::Skipped => {}
                }
            }
        }
        Decision::ShortlistLlm => outcome.shortlisted = 1,
        Decision::Reject => {}
    }
    Ok(outcome)
}

/// The reader's reply to a shop quotes the parcel, and is not about it.
async fn sent_by_reader(state: &AppState, envelope: &Envelope) -> Result<bool, String> {
    let stored = state
        .store
        .list_message_directions_by_ids(std::slice::from_ref(&envelope.id))
        .await
        .map_err(|e| e.to_string())?;
    let direction = match stored.get(&envelope.id) {
        Some(known) if *known != MessageDirection::Unknown => *known,
        _ => {
            let is_self = self_matcher(state, &envelope.account_id)
                .await
                .map_err(|e| e.to_string())?;
            MessageDirection::for_message(is_self(&envelope.from.email), envelope.flags)
        }
    };
    Ok(direction == MessageDirection::Outbound)
}

fn summary_add(summary: &mut DeliveryScanSummary, outcome: ScanOutcome) {
    summary.scanned += outcome.scanned;
    summary.created += outcome.created;
    summary.updated += outcome.updated;
    summary.shortlisted += outcome.shortlisted;
    summary.model_calls += outcome.model_calls;
}

fn parse_filter(filter: Option<&str>) -> DeliveryListFilter {
    match filter.unwrap_or("active") {
        "delivered" => DeliveryListFilter::Delivered,
        "all" => DeliveryListFilter::All,
        "dismissed" => DeliveryListFilter::Dismissed,
        _ => DeliveryListFilter::Active,
    }
}

fn domain_of(email: &str) -> String {
    email.rsplit('@').next().unwrap_or("").trim().to_lowercase()
}

fn to_data(d: Delivery) -> DeliveryData {
    DeliveryData {
        id: d.id,
        account_id: d.account_id,
        merchant: d.merchant,
        carrier: d.carrier,
        tracking_number: d.tracking_number,
        tracking_url: d.tracking_url,
        order_number: d.order_number,
        status: d.status,
        eta_from: d.eta_from,
        eta_until: d.eta_until,
        delivered_at: d.delivered_at,
        items: d
            .items
            .into_iter()
            .map(|i| DeliveryItemData {
                name: i.name,
                quantity: i.quantity,
            })
            .collect(),
        confidence: d.confidence,
        source: d.source,
        thread_id: d.thread_id,
        last_event_at: d.last_event_at,
        created_at: d.created_at,
        updated_at: d.updated_at,
        resolved_at: d.resolved_at,
        dismissed_at: d.dismissed_at,
        message_ids: Vec::new(),
    }
}
