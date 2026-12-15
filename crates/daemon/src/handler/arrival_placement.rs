use super::conversation_shape::{conversation_shape, human_address, Shape, ShapeInputs};
use super::desk_lanes::is_outbound;
use super::mail_kind::{self, SenderKind};
use super::sender_context::{self_matcher, Senders};
use super::HandlerError;
use crate::state::AppState;
use chrono::Utc;
use mxr_core::id::{AccountId, MessageId, ThreadId};
use mxr_protocol::{DaemonEvent, KindRuleData};
use mxr_store::{ArrivalPlacement, DeskMessage};
use std::collections::{HashMap, HashSet};
pub(super) const PLACE_BATCH: u32 = 400;
const NOT_SURE_COPIED_KNOWN: &str = "copied_known";

fn rule_id(rule: KindRuleData) -> String {
    serde_json::to_value(rule)
        .ok()
        .and_then(|value| value.as_str().map(str::to_string))
        .unwrap_or_else(|| "person".to_string())
}

pub(super) fn place_message(
    message: &DeskMessage,
    thread: &[DeskMessage],
    senders: &Senders,
    is_self: &dyn Fn(&str) -> bool,
    shape: super::conversation_shape::ShapeConfig,
    spam: bool,
) -> ArrivalPlacement {
    if let Some(assessment) = senders.assessments.get(&message.id) {
        return ArrivalPlacement {
            message_id: message.id.clone(),
            mode: assessment.home.clone(),
            rule: assessment.deciding.rule.clone(),
            reason: assessment.deciding.reason.clone(),
            not_sure: assessment.not_sure.clone(),
        };
    }
    let placed =
        |mode: &str, rule: String, reason: String, not_sure: Option<String>| ArrivalPlacement {
            message_id: message.id.clone(),
            mode: mode.to_string(),
            rule,
            reason,
            not_sure,
        };
    if spam {
        return placed("spam", "spam".into(), "in Spam".into(), None);
    }
    let signals = senders.signals(message, is_self);
    let judged = mail_kind::classify(&signals);
    place_classified(message, thread, senders, is_self, shape, spam, &signals, judged)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn place_classified(
    message: &DeskMessage,
    thread: &[DeskMessage],
    senders: &Senders,
    is_self: &dyn Fn(&str) -> bool,
    shape: super::conversation_shape::ShapeConfig,
    spam: bool,
    signals: &mail_kind::KindSignals<'_>,
    judged: mail_kind::Classification,
) -> ArrivalPlacement {
    if let Some(assessment) = senders.assessments.get(&message.id) {
        return ArrivalPlacement {
            message_id: message.id.clone(),
            mode: assessment.home.clone(),
            rule: assessment.deciding.rule.clone(),
            reason: assessment.deciding.reason.clone(),
            not_sure: assessment.not_sure.clone(),
        };
    }
    let placed =
        |mode: &str, rule: String, reason: String, not_sure: Option<String>| ArrivalPlacement {
            message_id: message.id.clone(),
            mode: mode.to_string(),
            rule,
            reason,
            not_sure,
        };
    if spam {
        return placed("spam", "spam".into(), "in Spam".into(), None);
    }
    let described = mail_kind::describe_classified(signals, judged);
    let rule = rule_id(described.rule);
    match judged.kind {
        SenderKind::Denied => placed("screened_out", rule, described.reason, None),
        SenderKind::List => placed("reading", rule, described.reason, None),
        SenderKind::Automated => placed("updates", rule, described.reason, None),
        SenderKind::Person => {
            let person_sender = |m: &DeskMessage| {
                if m.id == message.id {
                    return true;
                }
                mail_kind::classify(&senders.signals(m, is_self)).kind == SenderKind::Person
            };
            let human = |email: &str| human_address(email, &senders.screener);
            let kept = |m: &DeskMessage| senders.kept_in_messages(m, is_self);
            let shape = conversation_shape(
                thread,
                &ShapeInputs {
                    is_self,
                    person_sender: &person_sender,
                    human_address: &human,
                    kept_in_messages: &kept,
                    config: shape,
                },
            );
            if shape == Shape::Copied {
                let not_sure = (signals.written_to
                    && !signals.addressed
                    && message.cc.iter().any(|address| is_self(&address.email)))
                .then(|| NOT_SURE_COPIED_KNOWN.to_string());
                placed(
                    "updates",
                    rule_id(KindRuleData::Copied),
                    mail_kind::COPIED_REASON.to_string(),
                    not_sure,
                )
            } else {
                placed("messages", rule, described.reason, None)
            }
        }
    }
}

pub(super) struct Sorted {
    pub(super) placements: Vec<ArrivalPlacement>,
    sent: Vec<MessageId>,
}

pub(super) async fn place_all(
    state: &AppState,
    account_id: &AccountId,
    wanted: &[(MessageId, ThreadId, bool)],
) -> Result<Sorted, HandlerError> {
    let mut threads: Vec<ThreadId> = wanted
        .iter()
        .map(|(_, thread, _)| thread.clone())
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    threads.sort_by_key(ThreadId::as_str);
    let mut messages = Vec::new();
    for chunk in threads.chunks(super::mode_marks::MEMBERSHIP_MAX_THREADS) {
        messages.extend(
            state
                .store
                .desk_messages_in_threads(account_id, chunk)
                .await?,
        );
    }
    let senders = Senders::load(state, account_id, &messages).await?;
    let is_self = self_matcher(state, account_id).await?;
    let shape = super::conversation_shape::shape_config(state);
    let by_thread: HashMap<&ThreadId, &[DeskMessage]> = messages
        .chunk_by(|a, b| a.thread_id == b.thread_id)
        .map(|thread| (&thread[0].thread_id, thread))
        .collect();
    let mut sorted = Sorted {
        placements: Vec::new(),
        sent: Vec::new(),
    };
    for (message_id, thread_id, spam) in wanted {
        let Some(thread) = by_thread.get(thread_id) else {
            continue;
        };
        let Some(message) = thread.iter().find(|m| &m.id == message_id) else {
            continue;
        };
        if is_outbound(message, &is_self) {
            sorted.sent.push(message_id.clone());
            continue;
        }
        if !senders.assessments.contains_key(message_id) {
            continue;
        }
        sorted.placements.push(place_message(
            message, thread, &senders, &is_self, shape, *spam,
        ));
    }
    Ok(sorted)
}

pub(crate) async fn place_pending(
    state: &AppState,
    account_id: &AccountId,
) -> Result<u32, HandlerError> {
    let _sorting = state.rule_mutation_gate.lock().await;
    let started = std::time::Instant::now();
    let mut placed = 0u32;
    loop {
        let pending = state
            .store
            .pending_arrivals(account_id, PLACE_BATCH)
            .await?;
        if pending.is_empty() {
            break;
        }
        let mut sent: Vec<MessageId> = Vec::new();
        let mut wanted: Vec<(MessageId, ThreadId, bool)> = Vec::new();
        for row in pending {
            if row.outbound {
                sent.push(row.message_id);
            } else {
                wanted.push((row.message_id, row.thread_id, row.spam));
            }
        }
        let ids: Vec<_> = wanted.iter().map(|(id, _, _)| id.clone()).collect();
        super::arrival_rules::classify_pending(state, account_id, &ids).await?;
        let sorted = place_all(state, account_id, &wanted).await?;
        sent.extend(sorted.sent);
        let dropped = state.store.delete_arrivals(&sent).await?;
        let written = state
            .store
            .set_arrival_placements(&sorted.placements, Utc::now())
            .await?;
        placed = placed.saturating_add(u32::try_from(written).unwrap_or(u32::MAX));
        if written == 0 && dropped == 0 {
            break;
        }
    }
    if placed > 0 {
        tracing::info!(
            account = %account_id,
            placed,
            elapsed_ms = started.elapsed().as_secs_f64() * 1000.0,
            "arrivals placed"
        );
        modes_changed(state, account_id);
    }
    Ok(placed)
}

pub(super) fn modes_changed(state: &AppState, account_id: &AccountId) {
    crate::chimes::emit_daemon_event(
        state,
        DaemonEvent::ModesChanged {
            account_id: Some(account_id.clone()),
        },
    );
}
