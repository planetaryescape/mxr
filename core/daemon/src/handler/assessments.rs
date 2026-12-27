use super::{
    arrival_placement,
    desk_lanes::is_outbound,
    mail_kind,
    sender_context::{self_matcher, Senders},
    HandlerError,
};
use crate::state::AppState;
use mxr_core::{
    assessment::{AssessmentClaim, MailAssessment, CLASSIFIER_POLICY_VERSION},
    AccountId, MessageId,
};
use mxr_protocol::SenderKindData;
use mxr_store::DeskMessage;
use std::collections::{HashMap, HashSet};

#[cfg(test)]
pub(super) type BeforeCommit = std::sync::Arc<
    dyn Fn()
            -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), HandlerError>> + Send>>
        + Send
        + Sync,
>;

#[cfg(test)]
tokio::task_local! {
    pub(super) static BEFORE_COMMIT: BeforeCommit;
    pub(crate) static BEFORE_AUTHORITY_WRITE: std::sync::Arc<dyn Fn() + Send + Sync>;
    pub(super) static AFTER_RECONCILE_TICK: std::sync::Arc<dyn Fn() + Send + Sync>;
    pub(super) static RECONCILER_CONTEXT_TOKEN: std::sync::Arc<dyn Fn() -> Option<String> + Send + Sync>;
}

const SENDER_SETTLE_PAGE: u32 = 200;

async fn settle_senders(
    state: &AppState,
    account: &AccountId,
    unsettled: Vec<mxr_store::UnsettledSender>,
) -> Result<bool, HandlerError> {
    if unsettled.is_empty() {
        return Ok(false);
    }
    let checked = super::sender_context::sender_fact_digests(state, account, &unsettled).await?;
    let _alone = state.sender_facts_gate.write().await;
    state
        .store
        .settle_assessment_senders(account, &checked)
        .await?;
    Ok(true)
}

async fn settle_thread_senders(
    state: &AppState,
    account: &AccountId,
    threads: &[mxr_core::ThreadId],
) -> Result<bool, HandlerError> {
    let unsettled = state
        .store
        .unsettled_thread_senders(account, threads)
        .await?;
    settle_senders(state, account, unsettled).await
}

async fn settle_account_senders(
    state: &AppState,
    account: &AccountId,
) -> Result<bool, HandlerError> {
    let unsettled = state
        .store
        .unsettled_assessment_senders(account, SENDER_SETTLE_PAGE)
        .await?;
    settle_senders(state, account, unsettled).await
}

fn input_fingerprint(
    account: &AccountId,
    thread: &[DeskMessage],
    senders: &Senders,
    is_self: &dyn Fn(&str) -> bool,
    shape: super::conversation_shape::ShapeConfig,
    spam: &std::collections::HashSet<MessageId>,
) -> String {
    let observed: Vec<_> = thread
        .iter()
        .map(|m| {
            let signals = senders.signals(m, is_self);
            let owned: Vec<_> = std::iter::once(&m.from)
                .chain(&m.to)
                .chain(&m.cc)
                .chain(&m.bcc)
                .map(|a| (a.email.to_ascii_lowercase(), is_self(&a.email)))
                .collect();
            let e = &m.evidence;
            let from_lower = m.from.email.to_ascii_lowercase();
            let list_lower = e
                .headers
                .list_id
                .as_deref()
                .or(m.list_id.as_deref())
                .map(str::to_ascii_lowercase);
            let corrections: Vec<_> = signals
                .corrections
                .iter()
                .filter(|c| {
                    c.profile.sender == from_lower
                        || match (&c.profile.list_id, &list_lower) {
                            (Some(a), Some(b)) => b == a || b.contains(&format!("<{a}>")),
                            _ => false,
                        }
                })
                .collect();
            serde_json::json!({
                "message": [m.id, m.seq, m.thread_id, m.direction, m.date, m.from, m.to, m.cc, m.bcc,
                    m.subject, m.list_id, m.unsubscribe, m.trashed, m.flags.bits() & (mxr_core::MessageFlags::SPAM | mxr_core::MessageFlags::TRASH).bits(), m.is_delivery, m.is_invite],
                "evidence": [e.headers, e.previous_text, e.written_text(), e.same_domain,
                    e.thread_correspondence, e.files, e.html_page.as_ref().map(|p| (p.links, p.has_unsubscribe_link, p.has_hidden_text, p.layout_tables, p.tracking_pixels))],
                "sender": [signals.sender.wrote_to, signals.sender.templated,
                    signals.written_to, format!("{:?}", signals.decision), format!("{:?}", signals.moved),
                    format!("{:?}", signals.treatment), corrections],
                "recipient": [signals.reply_request, signals.recipients, signals.addressed],
                "owned": owned,
                "spam_boundary": spam.contains(&m.id),
            }).to_string()
        })
        .collect();
    let fingerprint_input = match super::neural_mode::active_model_id() {
        Some(model_id) => {
            format!("{CLASSIFIER_POLICY_VERSION}|{model_id}|{account}|{shape:?}|{observed:?}")
        }
        None => format!("{CLASSIFIER_POLICY_VERSION}|{account}|{shape:?}|{observed:?}"),
    };
    mxr_store::assessment_fingerprint(&fingerprint_input)
}

async fn spam_boundaries(
    state: &AppState,
    messages: &[DeskMessage],
) -> Result<std::collections::HashSet<MessageId>, HandlerError> {
    let ids: Vec<_> = messages
        .iter()
        .filter(|m| m.trashed)
        .map(|m| m.id.clone())
        .collect();
    Ok(state
        .store
        .list_envelopes_by_ids(&ids)
        .await?
        .into_iter()
        .filter(|m| {
            m.flags.contains(mxr_core::MessageFlags::SPAM)
                || m.label_provider_ids.iter().any(|label| label == "SPAM")
        })
        .map(|m| m.id)
        .collect())
}

pub(super) async fn fresh_stored(
    state: &AppState,
    account: &AccountId,
    mut stored: HashMap<MessageId, MailAssessment>,
) -> Result<HashMap<MessageId, MailAssessment>, HandlerError> {
    let _config = state.assessment_config_gate.read().await;
    let ids: Vec<_> = stored.keys().cloned().collect();
    let envelopes = state.store.list_envelopes_by_ids(&ids).await?;
    let mut threads: Vec<_> = envelopes
        .iter()
        .filter(|m| &m.account_id == account)
        .map(|m| m.thread_id.clone())
        .collect();
    threads.sort_by_key(mxr_core::ThreadId::as_str);
    threads.dedup();
    for _ in 0..3 {
        let revision = state
            .store
            .assessment_thread_revisions(account, &threads)
            .await?;
        let mut messages = Vec::new();
        for chunk in threads.chunks(super::mode_marks::MEMBERSHIP_MAX_THREADS) {
            messages.extend(state.store.desk_messages_in_threads(account, chunk).await?);
        }
        let spam = spam_boundaries(state, &messages).await?;
        let senders = Senders::load_raw(state, account, &messages).await?;
        let own = self_matcher(state, account).await?;
        let shape = super::conversation_shape::shape_config(state);
        let mut valid = std::collections::HashSet::new();
        for thread in messages.chunk_by(|a, b| a.thread_id == b.thread_id) {
            let fingerprint = input_fingerprint(account, thread, &senders, &own, shape, &spam);
            valid.extend(
                thread
                    .iter()
                    .filter(|m| {
                        stored
                            .get(&m.id)
                            .is_some_and(|a| a.input_fingerprint == fingerprint)
                    })
                    .map(|m| m.id.clone()),
            );
        }
        if revision
            == state
                .store
                .assessment_thread_revisions(account, &threads)
                .await?
        {
            stored.retain(|id, _| valid.contains(id));
            return Ok(stored);
        }
    }
    Ok(HashMap::new())
}

/// How long a read may wait for a sort. A sync can hold the one writer for
/// several seconds. A test must not depend on how busy the computer is.
#[cfg(not(test))]
pub(super) const READ_SORT_WAIT: std::time::Duration = std::time::Duration::from_millis(500);
#[cfg(test)]
pub(super) const READ_SORT_WAIT: std::time::Duration = std::time::Duration::from_secs(60);

/// A read sorts the few conversations that arrived since the last pass, so it
/// can show new mail at once. After the first sync there are thousands. Each
/// sort waits for the reconciler and for the other reads, and Now took up to
/// 47 s, so a read then answers with what the reconciler has sorted.
pub(super) async fn sort_for_read(
    state: &AppState,
    account: &AccountId,
    unsorted: &HashSet<mxr_core::ThreadId>,
) -> Result<bool, HandlerError> {
    if unsorted.is_empty() || unsorted.len() > super::mode_marks::MEMBERSHIP_MAX_THREADS {
        return Ok(false);
    }
    let threads: Vec<_> = unsorted.iter().cloned().collect();
    let sort = materialize_thread_ids(state, account, &threads);
    if let Ok(sorted) = tokio::time::timeout(READ_SORT_WAIT, sort).await {
        sorted?;
    }
    Ok(true)
}

pub(super) async fn materialize_thread_ids(
    state: &AppState,
    account: &AccountId,
    threads: &[mxr_core::ThreadId],
) -> Result<HashMap<MessageId, MailAssessment>, HandlerError> {
    let mut threads = threads.to_vec();
    threads.sort_by_key(mxr_core::ThreadId::as_str);
    threads.dedup();
    materialize_threads(state, account, &threads, || async {
        #[cfg(test)]
        if let Ok(hook) = BEFORE_COMMIT.try_with(std::sync::Arc::clone) {
            hook().await?;
        }
        Ok(())
    })
    .await
}

pub(super) async fn materialize_threads<F, Fut>(
    state: &AppState,
    account: &AccountId,
    threads: &[mxr_core::ThreadId],
    before_commit: F,
) -> Result<HashMap<MessageId, MailAssessment>, HandlerError>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Result<(), HandlerError>>,
{
    Ok(
        materialize_threads_at(state, account, threads, before_commit, chrono::Utc::now())
            .await?
            .0,
    )
}

pub(super) async fn materialize_threads_at<F, Fut>(
    state: &AppState,
    account: &AccountId,
    threads: &[mxr_core::ThreadId],
    mut before_commit: F,
    projection_now: chrono::DateTime<chrono::Utc>,
) -> Result<
    (
        HashMap<MessageId, MailAssessment>,
        mxr_todo::pass::PassSummary,
    ),
    HandlerError,
>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Result<(), HandlerError>>,
{
    let _config = state.assessment_config_gate.read().await;
    let mut projected = mxr_todo::pass::PassSummary::default();
    for _ in 0..3 {
        settle_thread_senders(state, account, threads).await?;
        let facts = state.sender_facts_gate.read().await;
        let revision = state
            .store
            .assessment_thread_revisions(account, threads)
            .await?;
        if !state
            .store
            .unsettled_thread_senders(account, threads)
            .await?
            .is_empty()
        {
            continue;
        }
        let mut messages = Vec::new();
        for chunk in threads.chunks(super::mode_marks::MEMBERSHIP_MAX_THREADS) {
            messages.extend(state.store.desk_messages_in_threads(account, chunk).await?);
        }
        let spam = spam_boundaries(state, &messages).await?;
        let senders = Senders::load_raw(state, account, &messages).await?;
        let is_self = self_matcher(state, account).await?;
        let shape = super::conversation_shape::shape_config(state);
        let ids: Vec<_> = messages.iter().map(|m| m.id.clone()).collect();
        let (stored, _) = state
            .store
            .assessment_facets_for_messages(account, &ids)
            .await?;
        let (answers, messages, senders, is_self) = {
            let account = account.clone();
            tokio::task::spawn_blocking(move || {
                let answers = classify_threads_batch(
                    &account, &messages, &senders, &is_self, shape, &spam, &stored,
                );
                (answers, messages, senders, is_self)
            })
            .await
            .map_err(|error| HandlerError::from(error.to_string()))?
        };
        before_commit().await?;
        let asks =
            super::ask_assessments::prepare(state, account, &messages, &senders, &is_self).await?;
        if !state
            .store
            .save_assessment_facets(account, &revision, &answers, &asks)
            .await?
        {
            continue;
        }
        drop(asks);
        drop(facts);
        projected.add(
            &replay_projections_at(state, account, projection_now)
                .await?
                .1,
        );
        let mut persisted = state
            .store
            .assessments_for_messages(account, CLASSIFIER_POLICY_VERSION, &ids)
            .await?;
        let inbound: std::collections::HashSet<_> = messages
            .iter()
            .filter(|m| !is_outbound(m, &is_self))
            .map(|m| &m.id)
            .collect();
        persisted.retain(|id, _| inbound.contains(id));
        if revision
            == state
                .store
                .assessment_thread_revisions(account, threads)
                .await?
        {
            return Ok((persisted, projected));
        }
    }
    Ok((HashMap::new(), projected))
}

#[allow(clippy::too_many_arguments)]
fn classify_threads_batch(
    account: &AccountId,
    messages: &[DeskMessage],
    senders: &Senders,
    is_self: &dyn Fn(&str) -> bool,
    shape: super::conversation_shape::ShapeConfig,
    spam: &std::collections::HashSet<MessageId>,
    stored: &HashMap<MessageId, MailAssessment>,
) -> Vec<MailAssessment> {
    let mut answers = Vec::new();
    for thread in messages.chunk_by(|a, b| a.thread_id == b.thread_id) {
        let fingerprint = input_fingerprint(account, thread, senders, is_self, shape, spam);
        let mut cache = arrival_placement::ThreadPlacementCache::default();
        for message in thread {
            if is_outbound(message, is_self) {
                continue;
            }
            if stored
                .get(&message.id)
                .is_some_and(|a| a.input_fingerprint == fingerprint)
            {
                continue;
            }
            let signals = senders.signals(message, is_self);
            let judged = cache.classify(message, senders, is_self);
            let who = mail_kind::describe_classified(&signals, judged);
            let second = mail_kind::second_home(&signals, judged);
            let mut placement = arrival_placement::place_classified_cached(
                message,
                thread,
                senders,
                is_self,
                shape,
                spam.contains(&message.id),
                &signals,
                judged,
                &mut cache,
            );
            if message.trashed && placement.mode != "spam" {
                placement.mode = "trash".into();
                placement.rule = "trash".into();
                placement.reason = "in Trash".into();
                placement.not_sure = None;
            }
            let source = match placement.rule.as_str() {
                "spam" | "trash" => "boundary",
                "decision" | "moved" => "you",
                "custom_rule" => "teaching_rule",
                _ => "rule",
            };
            let fallback = source == "rule" && placement.rule != "copied" && !judged.sure;
            if fallback && placement.not_sure.is_none() {
                placement.not_sure = Some("fallback".into());
            }
            if fallback {
                placement.reason = match placement.mode.as_str() {
                    "messages" => mxr_core::assessment::unsure_in("Messages"),
                    "reading" => mxr_core::assessment::unsure_in("Newsletters"),
                    _ => mxr_core::assessment::unsure_in("Notices"),
                };
            }
            let crowd = message.to.len() + message.cc.len() > shape.large_thread_recipients
                && !mail_kind::needs_reply(message, is_self);
            let also = second.filter(|second| {
                source == "rule"
                    && placement.rule != "copied"
                    && second.home != placement.mode
                    && !(crowd && second.home == "messages")
            });
            let deciding = AssessmentClaim {
                rule: if fallback {
                    "fallback".into()
                } else {
                    placement.rule
                },
                reason: placement.reason,
                source: if fallback { "fallback" } else { source }.into(),
                evidence: vec![
                    format!("message:{}:cached_headers_and_body", message.id),
                    format!("thread:{}:shape", message.thread_id),
                    format!(
                        "sender:{}:account_history_and_teaching",
                        message.from.email.to_ascii_lowercase()
                    ),
                ],
            };
            let overridden = if deciding.reason != who.reason {
                vec![AssessmentClaim {
                    rule: mail_kind::rule_name(who.rule),
                    reason: who.reason,
                    source: "who".into(),
                    evidence: vec![format!("message:{}:sender_and_purpose", message.id)],
                }]
            } else {
                Vec::new()
            };
            let assessment = MailAssessment {
                message_id: message.id.clone(),
                account_id: account.clone(),
                policy_version: CLASSIFIER_POLICY_VERSION.into(),
                facts: mail_kind::observed_facts(&signals),
                home: placement.mode,
                also,
                who: match who.kind {
                    SenderKindData::People => "person",
                    SenderKindData::Reading => "list",
                    SenderKindData::PaperTrail => "machine",
                    SenderKindData::ScreenedOut => "screened_out",
                }
                .into(),
                deciding,
                overridden,
                not_sure: placement.not_sure,
                fallback,
                pending_body: message.evidence.written_text().is_none(),
                input_fingerprint: fingerprint.clone(),
            };
            answers.push(assessment);
        }
    }
    answers
}

#[cfg(test)]
pub(crate) async fn reconcile_account(
    state: &AppState,
    account: &AccountId,
) -> Result<(), HandlerError> {
    reconcile_account_at(state, account, chrono::Utc::now()).await
}

#[cfg(test)]
pub(crate) async fn reconcile_account_at(
    state: &AppState,
    account: &AccountId,
    now: chrono::DateTime<chrono::Utc>,
) -> Result<(), HandlerError> {
    let mut after: Option<String> = None;
    loop {
        let threads = state
            .store
            .assessment_threads_page(account, after.as_deref(), 100)
            .await?;
        let Some(last) = threads.last() else {
            break;
        };
        after = Some(last.as_str());
        materialize_threads_at(state, account, &threads, || async { Ok(()) }, now).await?;
        tokio::task::yield_now().await;
    }
    let mut after = None;
    while let Some(last) =
        reconcile_dirty_page_at(state, account, after.as_deref(), None, now).await?
    {
        after = Some(last);
    }
    Ok(())
}

pub(crate) fn context_key(recipients: usize, timezone_token: Option<&str>) -> String {
    format!(
        "{CLASSIFIER_POLICY_VERSION}:{}:{recipients}:{timezone_token:?}",
        mxr_core::asks::ASKS_POLICY_VERSION
    )
}

fn reconciler_context_token() -> Option<String> {
    #[cfg(test)]
    if let Ok(resolve) = RECONCILER_CONTEXT_TOKEN.try_with(std::sync::Arc::clone) {
        return resolve();
    }
    mxr_store::asks_context_token().ok()
}

async fn backlog_hold(
    state: &AppState,
    pace: &mut mxr_semantic::IndexingPace,
    account: &AccountId,
) -> Option<tokio::time::Instant> {
    let hold = pace.hold().await;
    *state.sorting_power_saving.lock() = pace.saving();
    let until = hold?;
    let finished = state
        .store
        .dirty_assessment_threads(account, None)
        .await
        .is_ok_and(|threads| threads.is_empty());
    (!finished).then_some(until)
}

pub(crate) async fn reconciler_loop(
    state: std::sync::Arc<AppState>,
    mut pace: mxr_semantic::IndexingPace,
    mut shutdown: tokio::sync::watch::Receiver<bool>,
) {
    const BASE_TICK: std::time::Duration = std::time::Duration::from_secs(2);
    #[cfg(not(test))]
    const MAX_IDLE_TICK: std::time::Duration = std::time::Duration::from_secs(60);
    #[cfg(test)]
    const MAX_IDLE_TICK: std::time::Duration = BASE_TICK;
    let mut wait = BASE_TICK;
    let mut previous_shape = None;
    let mut previous_asks_context = None;
    let mut previous_todo_enabled = None;
    let mut settled_at: HashMap<AccountId, i64> = HashMap::new();
    let mut last_change_seq: Option<u64> = None;
    let mut last_revision: Option<i64> = None;
    let mut backlog = false;
    loop {
        if *shutdown.borrow() {
            break;
        }
        tokio::select! {
            () = tokio::time::sleep(wait) => {},
            changed = shutdown.changed() => {
                if changed.is_err() || *shutdown.borrow_and_update() { break; }
                continue;
            }
        }
        let config = state.config_snapshot();
        if !config.modes_enabled() {
            wait = MAX_IDLE_TICK;
            continue;
        }
        let shape = super::conversation_shape::shape_config(&state);
        let asks_context = reconciler_context_token();
        let todo_enabled = config.todos_enabled();
        let config_changed = previous_shape != Some(shape)
            || previous_asks_context != asks_context
            || previous_todo_enabled != Some(todo_enabled);
        let before_change_seq = state.store.change_feed().seq();
        let revision = state.store.assessment_input_revision().await.ok();
        if !config_changed
            && last_change_seq == Some(before_change_seq)
            && revision.is_some()
            && last_revision == revision
        {
            wait = (wait * 2).min(MAX_IDLE_TICK);
            #[cfg(test)]
            let _ = AFTER_RECONCILE_TICK.try_with(|observe| observe());
            continue;
        }
        if config_changed {
            let context = context_key(shape.large_thread_recipients, asks_context.as_deref());
            if let Err(error) = state.store.sync_assessment_context(&context).await {
                tracing::warn!(%error, "assessment initialization pending");
                wait = BASE_TICK;
                continue;
            }
            previous_shape = Some(shape);
            previous_asks_context = asks_context;
            previous_todo_enabled = Some(todo_enabled);
            settled_at.clear();
        }
        let before_change_seq = state.store.change_feed().seq();
        let revision = state.store.assessment_input_revision().await.ok();
        let Ok(accounts) = state.store.list_accounts().await else {
            last_change_seq = None;
            last_revision = None;
            wait = BASE_TICK;
            continue;
        };
        let mut did_work = false;
        let mut all_clean = true;
        let mut held_until: Option<tokio::time::Instant> = None;
        let mut account_state = Vec::with_capacity(accounts.len());
        for account in accounts {
            match settle_account_senders(&state, &account.id).await {
                Ok(settled) => did_work |= settled,
                Err(error) => {
                    tracing::warn!(account = %account.id, %error, "sender facts pending before assessment reconciliation");
                    settled_at.remove(&account.id);
                    all_clean = false;
                    continue;
                }
            }
            let since = match (settled_at.get(&account.id), revision) {
                (Some(&previous), Some(current)) if previous <= current => Some(previous),
                _ => None,
            };
            let settled = match (since, revision) {
                (Some(previous), Some(current)) if previous == current => true,
                (Some(previous), Some(_)) => matches!(
                    state
                        .store
                        .assessment_changes_since(&account.id, previous)
                        .await,
                    Ok(false)
                ),
                _ => false,
            };
            if !settled {
                let mut inbox_after = None;
                loop {
                    if backlog {
                        if let Some(until) = backlog_hold(&state, &mut pace, &account.id).await {
                            held_until = Some(until);
                            all_clean = false;
                            break;
                        }
                    }
                    let started = std::time::Instant::now();
                    let page = reconcile_dirty_inbox_page_at(
                        &state,
                        &account.id,
                        inbox_after.as_ref(),
                        chrono::Utc::now(),
                    )
                    .await;
                    pace.worked(started.elapsed());
                    match page {
                        Ok(Some(last)) => {
                            did_work = true;
                            backlog = true;
                            inbox_after = Some(last);
                        }
                        Ok(None) => break,
                        Err(error) => {
                            tracing::warn!(account = %account.id, %error, "inbox assessment reconciliation pending");
                            all_clean = false;
                            break;
                        }
                    }
                    if *shutdown.borrow() {
                        return;
                    }
                    tokio::task::yield_now().await;
                }
                match arrival_placement::place_pending(&state, &account.id).await {
                    Ok(placed) => {
                        did_work |= placed > 0;
                    }
                    Err(error) => {
                        tracing::warn!(account = %account.id, %error, "arrival placement pending after inbox assessment reconciliation");
                        all_clean = false;
                    }
                }
            }
            match super::asks_llm::enrich_account(&state, &account.id, chrono::Utc::now()).await {
                Ok(enriched) => {
                    if enriched.enriched > 0 {
                        let _ =
                            replay_projections_at(&state, &account.id, chrono::Utc::now()).await;
                    }
                    did_work |= enriched.enriched > 0 || enriched.has_more_due;
                }
                Err(error) => {
                    tracing::warn!(account = %account.id, %error, "asks LLM enrichment pending");
                }
            }
            match super::importance_watch::enrich_account(&state, &account.id, chrono::Utc::now())
                .await
            {
                Ok(watched) => {
                    did_work |= watched.evaluated > 0 || watched.has_more_due;
                }
                Err(error) => {
                    tracing::warn!(account = %account.id, %error, "importance watch pending");
                }
            }
            match super::calendar_events::enrich_account(&state, &account.id, chrono::Utc::now())
                .await
            {
                Ok(outcome) => {
                    did_work |= outcome.processed > 0 || outcome.found > 0 || outcome.has_more_due;
                }
                Err(error) => {
                    tracing::warn!(account = %account.id, %error, "calendar events enrichment pending");
                    all_clean = false;
                }
            }
            account_state.push((account, since, settled));
        }
        for (account, since, settled) in account_state {
            let mut after = None;
            let mut clean = true;
            loop {
                if backlog && !settled {
                    if let Some(until) = backlog_hold(&state, &mut pace, &account.id).await {
                        held_until = Some(until);
                        clean = false;
                        all_clean = false;
                        break;
                    }
                }
                let started = std::time::Instant::now();
                let result = if settled {
                    replay_projections_at(&state, &account.id, chrono::Utc::now())
                        .await
                        .map(|(replayed, _)| {
                            if replayed > 0 {
                                did_work = true;
                            }
                            (replayed == 100).then(String::new)
                        })
                } else {
                    reconcile_dirty_page_at(
                        &state,
                        &account.id,
                        after.as_deref(),
                        since,
                        chrono::Utc::now(),
                    )
                    .await
                };
                pace.worked(started.elapsed());
                match result {
                    Ok(Some(last)) => {
                        did_work = true;
                        backlog |= !settled;
                        after = Some(last);
                    }
                    Ok(None) => break,
                    Err(error) => {
                        tracing::warn!(account = %account.id, %error, "assessment reconciliation pending");
                        clean = false;
                        all_clean = false;
                        break;
                    }
                }
                if *shutdown.borrow() {
                    return;
                }
                tokio::task::yield_now().await;
            }
            match revision {
                Some(revision) if clean => {
                    settled_at.insert(account.id.clone(), revision);
                }
                _ => {
                    settled_at.remove(&account.id);
                    all_clean = false;
                }
            }
            match arrival_placement::place_pending(&state, &account.id).await {
                Ok(placed) => {
                    did_work |= placed > 0;
                }
                Err(error) => {
                    tracing::warn!(account = %account.id, %error, "arrival placement pending after assessment reconciliation");
                    all_clean = false;
                }
            }
        }
        backlog = held_until.is_some();
        if !backlog {
            *state.sorting_power_saving.lock() = None;
        }
        if all_clean && !did_work && revision.is_some() {
            last_change_seq = Some(before_change_seq);
            last_revision = revision;
            wait = (wait * 2).min(MAX_IDLE_TICK);
        } else {
            last_change_seq = None;
            last_revision = None;
            wait = held_until.filter(|_| !did_work).map_or(BASE_TICK, |until| {
                until
                    .saturating_duration_since(tokio::time::Instant::now())
                    .max(BASE_TICK)
            });
        }
        #[cfg(test)]
        let _ = AFTER_RECONCILE_TICK.try_with(|observe| observe());
    }
}

pub(crate) async fn replay_stored_projections(
    state: &AppState,
    account: &AccountId,
    now: chrono::DateTime<chrono::Utc>,
) -> Result<(usize, mxr_todo::pass::PassSummary), HandlerError> {
    replay_projections_at(state, account, now).await
}

async fn replay_projections_at(
    state: &AppState,
    account: &AccountId,
    now: chrono::DateTime<chrono::Utc>,
) -> Result<(usize, mxr_todo::pass::PassSummary), HandlerError> {
    if !state.config_snapshot().todos_enabled() {
        return Ok((0, mxr_todo::pass::PassSummary::default()));
    }
    let mut handled = Vec::new();
    let mut failure = None;
    for ticket in state.store.pending_asks_projections(account).await? {
        match mxr_todo::pass::project_stored_ask(
            &state.store,
            &super::todo_timing::pass_config(state, now),
            &ticket.message_id,
        )
        .await
        {
            Ok(mut summary) => {
                summary.created +=
                    super::alert_todos::project_payment_ask(state, &ticket.message_id, now).await?;
                handled.push((ticket, summary));
            }
            Err(error) => {
                tracing::warn!(message = %ticket.message_id, %error, "stored asks projection remains queued");
                failure.get_or_insert_with(|| HandlerError::from(error.to_string()));
            }
        }
    }
    let (tickets, summaries): (Vec<_>, Vec<_>) = handled.into_iter().unzip();
    let acknowledged = state.store.acknowledge_asks_projections(&tickets).await?;
    let mut projected = mxr_todo::pass::PassSummary::default();
    for (ticket, summary) in tickets.iter().zip(&summaries) {
        if acknowledged.contains(&ticket.message_id) {
            projected.add(summary);
        }
    }
    if let Some(error) = failure {
        return Err(error);
    }
    Ok((acknowledged.len(), projected))
}

#[cfg(test)]
pub(super) async fn reconcile_dirty_page(
    state: &AppState,
    account: &AccountId,
    after: Option<&str>,
) -> Result<Option<String>, HandlerError> {
    reconcile_dirty_page_at(state, account, after, None, chrono::Utc::now()).await
}

async fn reconcile_dirty_inbox_page_at(
    state: &AppState,
    account: &AccountId,
    after: Option<&mxr_store::InboxPageEnd>,
    now: chrono::DateTime<chrono::Utc>,
) -> Result<Option<mxr_store::InboxPageEnd>, HandlerError> {
    let (threads, end) = state
        .store
        .dirty_inbox_assessment_threads(account, after)
        .await?;
    if end.is_some() {
        materialize_threads_at(state, account, &threads, || async { Ok(()) }, now).await?;
    }
    Ok(end)
}

async fn reconcile_dirty_page_at(
    state: &AppState,
    account: &AccountId,
    after: Option<&str>,
    settled_revision: Option<i64>,
    now: chrono::DateTime<chrono::Utc>,
) -> Result<Option<String>, HandlerError> {
    let replayed = replay_projections_at(state, account, now).await?.0;
    let threads = match settled_revision {
        Some(revision) => {
            state
                .store
                .dirty_assessment_threads_since(account, after, revision)
                .await?
        }
        None => state.store.dirty_assessment_threads(account, after).await?,
    };
    let Some(last) = threads.last().map(mxr_core::ThreadId::as_str) else {
        return Ok((replayed == 100).then(|| after.unwrap_or_default().to_string()));
    };
    materialize_threads_at(state, account, &threads, || async { Ok(()) }, now).await?;
    Ok(Some(last))
}

pub(crate) async fn reconcile_messages(
    state: &AppState,
    account: &AccountId,
    ids: &[MessageId],
) -> Result<(), HandlerError> {
    reconcile_messages_at(state, account, ids, chrono::Utc::now()).await?;
    Ok(())
}

pub(crate) async fn reconcile_messages_at(
    state: &AppState,
    account: &AccountId,
    ids: &[MessageId],
    now: chrono::DateTime<chrono::Utc>,
) -> Result<mxr_todo::pass::PassSummary, HandlerError> {
    let mut summary = mxr_todo::pass::PassSummary::default();
    let mut threads: Vec<_> = state
        .store
        .list_envelopes_by_ids(ids)
        .await?
        .into_iter()
        .filter(|m| &m.account_id == account)
        .map(|m| m.thread_id)
        .collect();
    threads.sort_by_key(mxr_core::ThreadId::as_str);
    threads.dedup();
    for chunk in threads.chunks(100) {
        summary.add(
            &materialize_threads_at(state, account, chunk, || async { Ok(()) }, now)
                .await?
                .1,
        );
    }
    Ok(summary)
}
