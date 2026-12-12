use super::error::HandlerResult;
use crate::state::AppState;
use mxr_protocol::*;
use std::sync::Arc;

pub(super) async fn watch_cadence(
    state: &Arc<AppState>,
    account_id: &mxr_core::AccountId,
    email: &str,
    expected_days: Option<f64>,
    note: Option<String>,
    allow_list_sender: bool,
) -> HandlerResult {
    let entry = mxr_store::RelationshipWatchEntry {
        account_id: account_id.clone(),
        email: email.to_string(),
        expected_days,
        note,
        added_at: chrono::Utc::now(),
    };
    state.store.watch_cadence(&entry, allow_list_sender).await?;
    Ok(ResponseData::Ack)
}

pub(super) async fn unwatch_cadence(
    state: &Arc<AppState>,
    account_id: &mxr_core::AccountId,
    email: &str,
) -> HandlerResult {
    state.store.unwatch_cadence(account_id, email).await?;
    Ok(ResponseData::Ack)
}

pub(super) async fn list_cadence_watch(
    state: &Arc<AppState>,
    account_id: &mxr_core::AccountId,
) -> HandlerResult {
    let rows = state.store.list_cadence_watch(account_id).await?;
    Ok(ResponseData::CadenceWatchList {
        entries: rows
            .into_iter()
            .map(|r| mxr_protocol::RelationshipWatchEntryData {
                account_id: r.account_id,
                email: r.email,
                expected_days: r.expected_days,
                note: r.note,
                added_at: r.added_at,
            })
            .collect(),
    })
}

pub(super) async fn list_cadence_drift(
    state: &Arc<AppState>,
    account_id: &mxr_core::AccountId,
) -> HandlerResult {
    let rows = state.store.list_cadence_drift(account_id).await?;
    Ok(ResponseData::CadenceDriftList {
        rows: rows
            .into_iter()
            .map(|r| mxr_protocol::CadenceDriftRowData {
                email: r.email,
                display_name: r.display_name,
                last_contact_at: r.last_contact_at,
                expected_days: r.expected_days,
                drift_days: r.drift_days,
                total_volume: r.total_volume,
            })
            .collect(),
    })
}

pub(super) async fn send_time_recommendation(
    state: &Arc<AppState>,
    account_id: &mxr_core::AccountId,
    recipients: &[String],
    proposed_at: Option<chrono::DateTime<chrono::Utc>>,
) -> HandlerResult {
    use chrono::{Datelike, Timelike};
    let normalized_recipients: Vec<String> = recipients
        .iter()
        .map(|recipient| recipient.trim())
        .filter(|recipient| !recipient.is_empty())
        .map(str::to_string)
        .collect();
    if normalized_recipients.is_empty() {
        return Err("at least one recipient is required".into());
    }

    let (proposed_weekday, proposed_hour) = proposed_at.map_or((None, None), |at| {
        let wd = at.weekday().num_days_from_monday() as u8;
        let hr = at.hour() as u8;
        (Some(wd), Some(hr))
    });

    let mut rows = Vec::new();
    let mut best_windows = Vec::new();
    let mut confidence = mxr_protocol::SendTimeConfidenceData::High;
    for recipient in normalized_recipients {
        let rec = state
            .store
            .send_time_recommendation(account_id, &recipient)
            .await?;
        let row_confidence = send_time_confidence_data(rec.confidence);
        confidence = min_send_time_confidence(confidence, row_confidence);
        let row_windows = best_windows_for_recipient(&rec);
        best_windows.extend(row_windows.clone());
        let proposed_expected_reply_seconds = match (proposed_weekday, proposed_hour) {
            (Some(wd), Some(hr)) => rec.bucket_p50(wd, hr),
            _ => None,
        };
        rows.push(mxr_protocol::RecipientSendTimeRowData {
            email: rec.recipient,
            sample_count: rec.sample_count,
            proposed_expected_reply_seconds,
            best_expected_reply_seconds: rec.best_p50_seconds,
            best_windows: row_windows,
        });
    }
    best_windows.sort_by_key(|window| window.expected_reply_seconds);
    Ok(ResponseData::SendTimeRecommendationResponse {
        recommendation: mxr_protocol::SendTimeRecommendationData {
            proposed_at,
            proposed_weekday,
            proposed_hour,
            recipient_rows: rows,
            best_windows,
            confidence,
        },
    })
}

fn send_time_confidence_data(
    confidence: mxr_store::SendTimeConfidence,
) -> mxr_protocol::SendTimeConfidenceData {
    match confidence {
        mxr_store::SendTimeConfidence::Low => mxr_protocol::SendTimeConfidenceData::Low,
        mxr_store::SendTimeConfidence::Medium => mxr_protocol::SendTimeConfidenceData::Medium,
        mxr_store::SendTimeConfidence::High => mxr_protocol::SendTimeConfidenceData::High,
    }
}

fn min_send_time_confidence(
    left: mxr_protocol::SendTimeConfidenceData,
    right: mxr_protocol::SendTimeConfidenceData,
) -> mxr_protocol::SendTimeConfidenceData {
    use mxr_protocol::SendTimeConfidenceData::{High, Low, Medium};
    match (left, right) {
        (Low, _) | (_, Low) => Low,
        (Medium, _) | (_, Medium) => Medium,
        (High, High) => High,
    }
}

fn best_windows_for_recipient(
    rec: &mxr_store::SendTimeRecommendation,
) -> Vec<mxr_protocol::SendWindowData> {
    let Some(best) = rec.best_p50_seconds else {
        return Vec::new();
    };
    rec.buckets
        .iter()
        .filter(|bucket| bucket.p50_seconds == best)
        .map(|bucket| mxr_protocol::SendWindowData {
            weekday: bucket.weekday,
            hour_start: bucket.hour,
            hour_end: bucket.hour.saturating_add(1).min(24),
            expected_reply_seconds: bucket.p50_seconds,
        })
        .collect()
}
