use super::decisions_extract;
use super::error::HandlerResult;
use crate::state::AppState;
use mxr_protocol::*;
use std::sync::Arc;

pub(super) async fn rebuild_decision_log(
    state: &Arc<AppState>,
    account_id: &mxr_core::AccountId,
    since_days: u32,
) -> HandlerResult {
    let summary = decisions_extract::rebuild(state, account_id, since_days).await?;
    Ok(ResponseData::DecisionLogRebuildSummary {
        extracted: summary.extracted,
        skipped: summary.skipped,
        errors: summary.errors,
    })
}

pub(super) async fn list_decision_log(
    state: &Arc<AppState>,
    account_id: &mxr_core::AccountId,
    topic: Option<&str>,
    since_days: Option<u32>,
    limit: u32,
) -> HandlerResult {
    let rows = state
        .store
        .list_decisions(account_id, topic, since_days, limit)
        .await?;
    Ok(ResponseData::DecisionLog {
        decisions: rows
            .into_iter()
            .map(|r| mxr_protocol::DecisionLogEntryData {
                id: r.id,
                account_id: r.account_id,
                thread_id: r.thread_id,
                topic: r.topic,
                decision: r.decision,
                rationale: r.rationale,
                evidence_msg_ids: r.evidence_msg_ids,
                decided_at: r.decided_at,
                extracted_at: r.extracted_at,
            })
            .collect(),
    })
}

pub(super) async fn get_decision(state: &Arc<AppState>, id: &str) -> HandlerResult {
    let row = state.store.get_decision(id).await?;
    Ok(ResponseData::DecisionDetail {
        decision: row.map(|r| mxr_protocol::DecisionLogEntryData {
            id: r.id,
            account_id: r.account_id,
            thread_id: r.thread_id,
            topic: r.topic,
            decision: r.decision,
            rationale: r.rationale,
            evidence_msg_ids: r.evidence_msg_ids,
            decided_at: r.decided_at,
            extracted_at: r.extracted_at,
        }),
    })
}
