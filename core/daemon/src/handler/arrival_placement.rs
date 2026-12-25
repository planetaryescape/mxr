use super::conversation_shape::{conversation_shape, human_address, Shape, ShapeInputs};
use super::desk_lanes::is_outbound;
use super::mail_kind::{self, SenderKind};
use super::sender_context::{self_matcher, Senders};
use super::HandlerError;
use crate::state::AppState;
use chrono::{Duration, Utc};
use mxr_core::id::{AccountId, MessageId, ThreadId};
use mxr_protocol::{DaemonEvent, KindRuleData};
use mxr_store::{ArrivalPlacement, DeskMessage};
use std::collections::{HashMap, HashSet};
pub(super) const PLACE_BATCH: u32 = 400;
const READ_PLACE_BATCH: u32 = 100;
const PEOPLE_AND_TODOS_EVENT_LIMIT: usize = 50;
const PEOPLE_AND_TODOS_WINDOW_HOURS: i64 = 24;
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
    if let Some(early) = fast_placement(message, senders, spam) {
        return early;
    }
    let signals = senders.signals(message, is_self);
    let judged = mail_kind::classify(&signals);
    place_classified(
        message, thread, senders, is_self, shape, spam, &signals, judged,
    )
}

fn fast_placement(
    message: &DeskMessage,
    senders: &Senders,
    spam: bool,
) -> Option<ArrivalPlacement> {
    if let Some(assessment) = senders.assessments.get(&message.id) {
        return Some(ArrivalPlacement {
            message_id: message.id.clone(),
            mode: assessment.home.clone(),
            rule: assessment.deciding.rule.clone(),
            reason: assessment.deciding.reason.clone(),
            not_sure: assessment.not_sure.clone(),
        });
    }
    spam.then(|| ArrivalPlacement {
        message_id: message.id.clone(),
        mode: "spam".to_string(),
        rule: "spam".into(),
        reason: "in Spam".into(),
        not_sure: None,
    })
}

#[derive(Default)]
pub(super) struct ThreadPlacementCache {
    classifications: HashMap<MessageId, mail_kind::Classification>,
    shape: Option<Shape>,
}

impl ThreadPlacementCache {
    pub(super) fn classify(
        &mut self,
        message: &DeskMessage,
        senders: &Senders,
        is_self: &dyn Fn(&str) -> bool,
    ) -> mail_kind::Classification {
        if let Some(&judged) = self.classifications.get(&message.id) {
            return judged;
        }
        let judged = mail_kind::classify(&senders.signals(message, is_self));
        self.classifications.insert(message.id.clone(), judged);
        judged
    }

    pub(super) fn insert(&mut self, id: MessageId, judged: mail_kind::Classification) {
        self.classifications.insert(id, judged);
    }

    fn ensure_thread_classified(
        &mut self,
        thread: &[DeskMessage],
        senders: &Senders,
        is_self: &dyn Fn(&str) -> bool,
    ) {
        for message in thread {
            if !is_outbound(message, is_self) && !self.classifications.contains_key(&message.id) {
                let judged = mail_kind::classify(&senders.signals(message, is_self));
                self.classifications.insert(message.id.clone(), judged);
            }
        }
    }

    fn shape(
        &mut self,
        thread: &[DeskMessage],
        senders: &Senders,
        is_self: &dyn Fn(&str) -> bool,
        config: super::conversation_shape::ShapeConfig,
    ) -> &Shape {
        if self.shape.is_none() {
            self.ensure_thread_classified(thread, senders, is_self);
            let classifications = &self.classifications;
            let person_sender = |m: &DeskMessage| {
                classifications
                    .get(&m.id)
                    .is_some_and(|c| c.kind == SenderKind::Person)
            };
            let human = |email: &str| human_address(email, &senders.screener);
            let kept = |m: &DeskMessage| {
                classifications
                    .get(&m.id)
                    .is_some_and(|&c| mail_kind::is_kept_in_messages(c))
            };
            self.shape = Some(conversation_shape(
                thread,
                &ShapeInputs {
                    is_self,
                    person_sender: &person_sender,
                    human_address: &human,
                    kept_in_messages: &kept,
                    config,
                },
            ));
        }
        self.shape.as_ref().expect("shape initialized above")
    }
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
    let mut cache = ThreadPlacementCache::default();
    cache.insert(message.id.clone(), judged);
    place_classified_cached(
        message, thread, senders, is_self, shape, spam, signals, judged, &mut cache,
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn place_classified_cached(
    message: &DeskMessage,
    thread: &[DeskMessage],
    senders: &Senders,
    is_self: &dyn Fn(&str) -> bool,
    shape: super::conversation_shape::ShapeConfig,
    spam: bool,
    signals: &mail_kind::KindSignals<'_>,
    judged: mail_kind::Classification,
    cache: &mut ThreadPlacementCache,
) -> ArrivalPlacement {
    if let Some(early) = fast_placement(message, senders, spam) {
        return early;
    }
    let placed =
        |mode: &str, rule: String, reason: String, not_sure: Option<String>| ArrivalPlacement {
            message_id: message.id.clone(),
            mode: mode.to_string(),
            rule,
            reason,
            not_sure,
        };
    let described = mail_kind::describe_classified(signals, judged);
    let rule = rule_id(described.rule);
    match judged.kind {
        SenderKind::Denied => placed("screened_out", rule, described.reason, None),
        SenderKind::List => placed("reading", rule, described.reason, None),
        SenderKind::Automated => placed("updates", rule, described.reason, None),
        SenderKind::Person => {
            cache.insert(message.id.clone(), judged);
            let shape = cache.shape(thread, senders, is_self, shape);
            if *shape == Shape::Copied {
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

#[derive(Default)]
struct Placed {
    count: u32,
    ids: Vec<MessageId>,
    being_written: Vec<MessageId>,
}

/// Places everything that waits. For the background passes, which have time.
pub(crate) async fn place_pending(
    state: &AppState,
    account_id: &AccountId,
) -> Result<u32, HandlerError> {
    let _sorting = state.rule_mutation_gate.lock().await;
    let started = std::time::Instant::now();
    let mut placed = Placed::default();
    place_batches(state, account_id, PLACE_BATCH, &mut placed).await?;
    announce_placed(state, account_id, started, placed).await
}

/// Places what it can within `wait`, so a page can show new mail at once. The
/// pass after each sync and the reconciler place the rest.
pub(super) async fn place_for_read(
    state: &AppState,
    account_id: &AccountId,
    wait: std::time::Duration,
) -> Result<u32, HandlerError> {
    let deadline = tokio::time::Instant::now() + wait;
    let Ok(_sorting) = tokio::time::timeout_at(deadline, state.rule_mutation_gate.lock()).await
    else {
        return Ok(0);
    };
    let started = std::time::Instant::now();
    let mut placed = Placed::default();
    let placing = place_batches(state, account_id, READ_PLACE_BATCH, &mut placed);
    if let Ok(done) = tokio::time::timeout_at(deadline, placing).await {
        done?;
    }
    announce_placed(state, account_id, started, placed).await
}

async fn place_batches(
    state: &AppState,
    account_id: &AccountId,
    batch: u32,
    placed: &mut Placed,
) -> Result<(), HandlerError> {
    loop {
        let pending = state.store.pending_arrivals(account_id, batch).await?;
        if pending.is_empty() {
            return Ok(());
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
        placed.being_written = sorted
            .placements
            .iter()
            .map(|placement| placement.message_id.clone())
            .collect();
        let written = state
            .store
            .set_arrival_placements(&sorted.placements, Utc::now())
            .await?;
        placed.ids.append(&mut placed.being_written);
        placed.count = placed
            .count
            .saturating_add(u32::try_from(written).unwrap_or(u32::MAX));
        if written == 0 && dropped == 0 {
            return Ok(());
        }
    }
}

async fn announce_placed(
    state: &AppState,
    account_id: &AccountId,
    started: std::time::Instant,
    mut placed: Placed,
) -> Result<u32, HandlerError> {
    if !placed.being_written.is_empty() {
        let rows = state.store.arrivals_by_ids(&placed.being_written).await?;
        for row in rows.into_iter().filter(|row| row.mode.is_some()) {
            placed.count = placed.count.saturating_add(1);
            placed.ids.push(row.message_id);
        }
    }
    if placed.count > 0 {
        tracing::info!(
            account = %account_id,
            placed = placed.count,
            elapsed_ms = started.elapsed().as_secs_f64() * 1000.0,
            "arrivals placed"
        );
        modes_changed(state, account_id);
        people_and_todos_arrived(state, account_id, &placed.ids).await?;
    }
    Ok(placed.count)
}

async fn people_and_todos_arrived(
    state: &AppState,
    account_id: &AccountId,
    placed: &[MessageId],
) -> Result<(), HandlerError> {
    let recent = Utc::now() - Duration::hours(PEOPLE_AND_TODOS_WINDOW_HOURS);
    let mut rows = Vec::new();
    for chunk in placed.chunks(PLACE_BATCH as usize) {
        rows.extend(state.store.arrivals_by_ids(chunk).await?);
    }
    rows.retain(|row| {
        row.unread
            && row.date >= recent
            && (row.effective == "messages" || (row.also_todo && row.effective != "spam"))
    });
    if rows.is_empty() {
        return Ok(());
    }
    rows.sort_by_key(|row| std::cmp::Reverse(row.date));
    rows.truncate(PEOPLE_AND_TODOS_EVENT_LIMIT);
    crate::chimes::emit_daemon_event(
        state,
        DaemonEvent::PeopleAndTodosArrived {
            account_id: account_id.clone(),
            items: rows.into_iter().map(super::arrival_item::item).collect(),
        },
    );
    Ok(())
}

pub(super) fn modes_changed(state: &AppState, account_id: &AccountId) {
    crate::chimes::emit_daemon_event(
        state,
        DaemonEvent::ModesChanged {
            account_id: Some(account_id.clone()),
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use mxr_core::types::{Address, MessageFlags, UnsubscribeMethod};

    fn desk_message(
        thread_id: &ThreadId,
        from: &str,
        to: &str,
        cc: &[&str],
        seq: i64,
    ) -> DeskMessage {
        DeskMessage {
            evidence: Default::default(),
            id: MessageId::new(),
            seq,
            thread_id: thread_id.clone(),
            direction: "inbound".into(),
            date: Utc::now(),
            flags: MessageFlags::empty(),
            from: Address {
                name: Some("Alice".into()),
                email: from.into(),
            },
            to: vec![Address {
                name: None,
                email: to.into(),
            }],
            cc: cc
                .iter()
                .map(|email| Address {
                    name: None,
                    email: (*email).into(),
                })
                .collect(),
            bcc: vec![],
            subject: "Re: lunch".into(),
            list_id: None,
            unsubscribe: UnsubscribeMethod::None,
            in_inbox: true,
            trashed: false,
            snoozed: false,
            is_invite: false,
            is_delivery: false,
        }
    }

    #[test]
    fn thread_placement_cache_matches_uncached_placement_and_caches_once_per_message() {
        let thread_id = ThreadId::new();
        let thread = vec![
            desk_message(
                &thread_id,
                "alice@example.com",
                "bob@example.com",
                &["me@example.com"],
                1,
            ),
            desk_message(
                &thread_id,
                "carol@example.com",
                "bob@example.com",
                &["me@example.com"],
                2,
            ),
            desk_message(
                &thread_id,
                "dave@example.com",
                "bob@example.com",
                &["me@example.com"],
                3,
            ),
        ];
        let senders = Senders {
            asks: HashMap::new(),
            assessments: HashMap::new(),
            contacts: HashMap::new(),
            written_to: HashSet::new(),
            screener: HashMap::new(),
            moves: HashMap::new(),
            treatments: HashMap::new(),
            corrections: Vec::new(),
        };
        let is_self = |email: &str| email.eq_ignore_ascii_case("me@example.com");
        let shape = super::super::conversation_shape::ShapeConfig::default();

        let mut cache = ThreadPlacementCache::default();
        for message in &thread {
            let signals = senders.signals(message, &is_self);
            let judged = cache.classify(message, &senders, &is_self);
            let cached = place_classified_cached(
                message, &thread, &senders, &is_self, shape, false, &signals, judged, &mut cache,
            );
            let uncached = place_classified(
                message, &thread, &senders, &is_self, shape, false, &signals, judged,
            );
            assert_eq!(cached.mode, uncached.mode);
            assert_eq!(cached.rule, uncached.rule);
            assert_eq!(cached.reason, uncached.reason);
            assert_eq!(cached.not_sure, uncached.not_sure);
        }
        assert_eq!(cache.classifications.len(), thread.len());
        assert_eq!(cache.shape, Some(Shape::Copied));
    }
}
