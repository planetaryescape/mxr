use super::alert_todos::Alert;
use super::modes::inbox_modes;
use super::places::{scoped_accounts, AccountKinds, Placed};
use super::updates_digest::{self, DigestInputs, Scope};
use super::{mode_done, HandlerError, HandlerResult};
use crate::state::AppState;
use chrono::{DateTime, Duration, Local, TimeZone, Utc};
use mxr_core::id::{AccountId, MessageId, ThreadId};
use mxr_core::MessageFlags;
use mxr_protocol::{
    ModeKindData, ResponseData, SenderKindData, UpdateSourceChangeData, UpdateSourceSettingData,
    UpdatesDigestData, UpdatesLetGoData,
};
use mxr_reader::{clean, ReaderConfig};
use mxr_store::{PlaceMessage, SourceLetGo, TodoRecord, UpdateFactRow};
use mxr_updates::{derive, Cuts, Fact, FactInput, RULES_VERSION};
use std::collections::{HashMap, HashSet};

pub(super) const MODE: &str = "updates";
const HISTORY_DAYS: i64 = 365;
const HISTORY_PER_SENDER: u32 = 20;
const FACTS_BODY_BATCH: usize = 64;
const HISTORY_SENDER_BATCH: usize = 100;

pub(super) struct Item {
    pub message: PlaceMessage,
    pub reason: String,
    pub corrected: bool,
    pub fact: Fact,
}

pub(super) fn cuts(state: &AppState) -> Cuts {
    cuts_from(&state.config_snapshot().updates.cuts)
}

pub(crate) fn cuts_from(configured: &[String]) -> Cuts {
    Cuts::parse(configured).unwrap_or_else(|error| {
        tracing::warn!(%error, "updates.cuts is invalid; using 08:00 and 16:30");
        Cuts::default()
    })
}

pub(super) async fn facts_for<Tz: TimeZone>(
    state: &AppState,
    messages: &[&PlaceMessage],
    tz: &Tz,
) -> Result<HashMap<MessageId, Fact>, HandlerError> {
    let mut facts = HashMap::with_capacity(messages.len());
    derive_or_load_facts(state, messages, tz, Some(&mut facts)).await?;
    Ok(facts)
}

async fn derive_or_load_facts<Tz: TimeZone>(
    state: &AppState,
    messages: &[&PlaceMessage],
    tz: &Tz,
    mut collected: Option<&mut HashMap<MessageId, Fact>>,
) -> Result<(), HandlerError> {
    if messages.is_empty() {
        return Ok(());
    }
    let ids: Vec<MessageId> = messages.iter().map(|m| m.id.clone()).collect();
    let cached = state.store.update_facts_for(&ids).await?;
    let mut stale: Vec<&PlaceMessage> = Vec::new();
    let mut bodiless: Vec<&PlaceMessage> = Vec::new();
    for message in messages {
        let fresh = cached
            .get(&message.id)
            .filter(|row| row.rules_version == RULES_VERSION)
            .and_then(|row| serde_json::from_str::<Fact>(&row.fact_json).ok());
        match fresh {
            Some(fact) => {
                if !fact.body_read {
                    bodiless.push(message);
                }
                if let Some(facts) = collected.as_deref_mut() {
                    facts.insert(message.id.clone(), fact);
                }
            }
            None => stale.push(message),
        }
    }
    drop(cached);
    if !bodiless.is_empty() {
        let ids: Vec<MessageId> = bodiless.iter().map(|m| m.id.clone()).collect();
        let arrived = state.store.update_body_message_ids(&ids).await?;
        for message in bodiless {
            if arrived.contains(&message.id) {
                if let Some(facts) = collected.as_deref_mut() {
                    facts.remove(&message.id);
                }
                stale.push(message);
            }
        }
    }
    if stale.is_empty() {
        return Ok(());
    }
    for chunk in stale.chunks(FACTS_BODY_BATCH) {
        let chunk_ids: Vec<MessageId> = chunk.iter().map(|m| m.id.clone()).collect();
        let bodies = state.store.update_body_texts(&chunk_ids).await?;
        let mut rows = Vec::with_capacity(chunk.len());
        for message in chunk {
            let body = bodies.get(&message.id).map(|(plain, html)| {
                clean(plain.as_deref(), html.as_deref(), &ReaderConfig::default()).content
            });
            let handling_time = state
                .store
                .message_arrival(&message.id)
                .await?
                .and_then(|a| a.received_at);
            let fact = derive(
                &FactInput {
                    subject: &message.subject,
                    body: body.as_deref(),
                    snippet: &message.snippet,
                    from_email: &message.from_email,
                    from_name: message.from_name.as_deref(),
                    list_id: message.list_id.as_deref(),
                    date: handling_time.unwrap_or(message.date),
                },
                tz,
            );
            match serde_json::to_string(&fact) {
                Ok(fact_json) => rows.push(UpdateFactRow {
                    message_id: message.id.clone(),
                    account_id: message.account_id.clone(),
                    source_key: fact.source_key.clone(),
                    template_key: fact.template_key.clone(),
                    message_date: message.date,
                    relevant_until: fact.window.as_ref().map(|window| window.until),
                    fact_json,
                    rules_version: RULES_VERSION,
                }),
                Err(error) => tracing::warn!(%error, "could not encode an update fact"),
            }
            if let Some(facts) = collected.as_deref_mut() {
                facts.insert(message.id.clone(), fact);
            }
        }
        if let Err(error) = state.store.upsert_update_facts(&rows, Utc::now()).await {
            tracing::warn!(%error, "could not cache update facts");
        }
    }
    Ok(())
}

pub(super) async fn items_for<Tz: TimeZone>(
    state: &AppState,
    placed: Vec<Placed>,
    tz: &Tz,
) -> Result<Vec<Item>, HandlerError> {
    let messages: Vec<&PlaceMessage> = placed.iter().map(|item| &item.message).collect();
    let mut facts = facts_for(state, &messages, tz).await?;
    Ok(placed
        .into_iter()
        .filter_map(|item| {
            let fact = facts.remove(&item.message.id)?;
            Some(Item {
                reason: item.kind.reason,
                corrected: item.kind.corrected,
                message: item.message,
                fact,
            })
        })
        .collect())
}

pub(super) async fn histories<Tz: TimeZone>(
    state: &AppState,
    items: &[Item],
    tz: &Tz,
) -> Result<updates_digest::Histories, HandlerError> {
    let mut by_account: HashMap<&AccountId, (HashSet<String>, DateTime<Utc>)> = HashMap::new();
    for item in items {
        let entry = by_account
            .entry(&item.message.account_id)
            .or_insert_with(|| (HashSet::new(), item.message.date));
        entry.0.insert(item.message.from_email.to_ascii_lowercase());
        entry.1 = entry.1.min(item.message.date);
    }
    let mut out = updates_digest::Histories::default();
    for (account, (senders, oldest)) in by_account {
        let mut senders: Vec<String> = senders.into_iter().collect();
        senders.sort_unstable();
        let since = oldest - Duration::days(HISTORY_DAYS);
        for sender_chunk in senders.chunks(HISTORY_SENDER_BATCH) {
            let earlier: Vec<PlaceMessage> = state
                .store
                .recent_from_senders(account, sender_chunk, since, HISTORY_PER_SENDER)
                .await?
                .into_iter()
                .filter(|m| m.direction != "outbound")
                .collect();
            let refs: Vec<&PlaceMessage> = earlier.iter().collect();
            let facts = facts_for(state, &refs, tz).await?;
            for message in &earlier {
                if let Some(fact) = facts.get(&message.id) {
                    out.add(account, message, fact);
                }
            }
        }
    }
    for item in items {
        out.add(&item.message.account_id, &item.message, &item.fact);
    }
    out.sort();
    Ok(out)
}

pub(super) async fn digest_from<Tz: TimeZone>(
    state: &AppState,
    accounts: &[AccountId],
    placed: Vec<Placed>,
    scope: &Scope,
    now: DateTime<Utc>,
    tz: &Tz,
) -> Result<(UpdatesDigestData, Vec<Item>, updates_digest::Selection), HandlerError>
where
    Tz::Offset: std::fmt::Display,
{
    let started = std::time::Instant::now();
    let placed = without_let_go(state, accounts, placed).await?;
    let items = items_for(state, placed, tz).await?;
    let ids: Vec<_> = items.iter().map(|item| item.message.id.clone()).collect();
    let filed = state.store.externally_filed_messages(None, &ids).await?;
    let histories = histories(state, &items, tz).await?;
    let mut sources = HashMap::new();
    let mut todos: Vec<TodoRecord> = Vec::new();
    let mut deliveries = Vec::new();
    let all_deliveries = state
        .store
        .list_deliveries(mxr_store::DeliveryListFilter::All)
        .await?;
    for account in accounts {
        for (key, row) in state.store.update_sources(account).await? {
            sources.insert((account.clone(), key), row);
        }
        let mut threads: Vec<_> = items
            .iter()
            .filter(|item| &item.message.account_id == account)
            .map(|item| item.message.thread_id.clone())
            .collect();
        threads.extend(
            all_deliveries
                .iter()
                .filter(|d| &d.account_id == account)
                .filter_map(|d| d.thread_id.clone()),
        );
        threads.sort_unstable_by_key(ThreadId::as_str);
        threads.dedup();
        for chunk in threads.chunks(500) {
            todos.extend(state.store.open_todos_for_threads(account, chunk).await?);
        }
    }
    let mut delivery_sources = HashMap::new();
    for delivery in all_deliveries {
        if !accounts.contains(&delivery.account_id) || delivery.dismissed_at.is_some() {
            continue;
        }
        let sources: HashSet<_> = state
            .store
            .delivery_message_ids(&delivery.id)
            .await?
            .into_iter()
            .collect();
        if sources.is_empty()
            || items
                .iter()
                .any(|item| item.message.is_delivery && sources.contains(&item.message.id))
        {
            delivery_sources.insert(delivery.id.clone(), sources);
            deliveries.push(delivery);
        }
    }
    let never_had_any = items.is_empty() && !state.store.any_update_facts(accounts).await?;
    let seen_key = seen_key(scope.account_id.as_ref());
    let last_seen = state.store.mode_last_viewed(&seen_key).await?;
    let alerts: Vec<(&PlaceMessage, Alert)> = items
        .iter()
        .filter_map(|item| Some((&item.message, Alert::of_fact(&item.fact)?)))
        .collect();
    let alert_notes = super::alert_todos::hold_notes(state, &alerts, now).await;
    let parcel_notes = super::alert_todos::parcel_notes(state, &deliveries, now).await;
    let (digest, selection) = updates_digest::compose(&DigestInputs {
        filed: &filed,
        items: &items,
        histories: &histories,
        sources: &sources,
        todos: &todos,
        deliveries: &deliveries,
        delivery_sources: &delivery_sources,
        alert_notes: &alert_notes,
        parcel_notes: &parcel_notes,
        cuts: &cuts(state),
        scope,
        last_seen,
        never_had_any,
        now,
        tz,
    });
    tracing::debug!(
        items = items.len(),
        elapsed_ms = started.elapsed().as_secs_f64() * 1000.0,
        "updates digest composed"
    );
    Ok((digest, items, selection))
}

async fn without_let_go(
    state: &AppState,
    accounts: &[AccountId],
    placed: Vec<Placed>,
) -> Result<Vec<Placed>, HandlerError> {
    let mut marks = HashMap::new();
    for account in accounts {
        marks.insert(
            account.clone(),
            state.store.mode_done_marks(account, MODE).await?,
        );
    }
    Ok(placed
        .into_iter()
        .filter(|item| {
            marks
                .get(&item.message.account_id)
                .and_then(|marks| marks.get(&item.message.thread_id))
                .is_none_or(|mark| !mark.saw(item.message.date, &item.message.id))
        })
        .collect())
}

fn seen_key(account_id: Option<&AccountId>) -> String {
    account_id.map_or_else(|| MODE.to_string(), |account| format!("{MODE}:{account}"))
}

async fn placed_updates(
    state: &AppState,
    accounts: &[AccountId],
) -> Result<Vec<Placed>, HandlerError> {
    Ok(inbox_modes(state, accounts).await?.updates)
}

pub(super) async fn get_digest(
    state: &AppState,
    account_id: Option<&AccountId>,
    cut: Option<DateTime<Utc>>,
    mark_seen: bool,
    expired: bool,
) -> HandlerResult {
    let digest = digest_at(
        state,
        account_id,
        cut,
        mark_seen,
        expired,
        Utc::now(),
        &Local,
    )
    .await?;
    Ok(ResponseData::UpdatesDigest { digest })
}

pub(super) async fn digest_at<Tz: TimeZone>(
    state: &AppState,
    account_id: Option<&AccountId>,
    cut: Option<DateTime<Utc>>,
    mark_seen: bool,
    expired: bool,
    now: DateTime<Utc>,
    tz: &Tz,
) -> Result<UpdatesDigestData, HandlerError>
where
    Tz::Offset: std::fmt::Display,
{
    let accounts = super::places::scoped_cached_accounts(state, account_id).await?;
    let placed = placed_updates(state, &accounts).await?;
    let scope = Scope {
        account_id: account_id.cloned(),
        cut,
        source_key: None,
        list_expired: expired,
    };
    let (digest, _, _) = Box::pin(digest_from(state, &accounts, placed, &scope, now, tz)).await?;
    if mark_seen {
        state
            .store
            .set_mode_viewed(&seen_key(account_id), now)
            .await?;
        for line in digest
            .needs_a_look
            .iter()
            .chain(&digest.changed)
            .chain(&digest.routine)
            .filter(|line| line.suggestion.is_some())
        {
            state
                .store
                .mark_update_source_suggested(&line.account_id, &line.source_key, now)
                .await?;
        }
    }
    Ok(digest)
}

pub(super) async fn let_go(
    state: &AppState,
    account_id: Option<&AccountId>,
    cut: Option<DateTime<Utc>>,
    source_key: Option<&str>,
    selection_token: Option<&str>,
    dry_run: bool,
) -> HandlerResult {
    let result = let_go_at(
        state,
        &LetGo {
            account_id,
            cut,
            source_key,
            selection_token,
            dry_run,
        },
        Utc::now(),
        &Local,
    )
    .await?;
    Ok(ResponseData::UpdatesLetGo { result })
}

pub(super) struct LetGo<'a> {
    pub account_id: Option<&'a AccountId>,
    pub cut: Option<DateTime<Utc>>,
    pub source_key: Option<&'a str>,
    pub selection_token: Option<&'a str>,
    pub dry_run: bool,
}

pub(super) async fn let_go_at<Tz: TimeZone>(
    state: &AppState,
    request: &LetGo<'_>,
    now: DateTime<Utc>,
    tz: &Tz,
) -> Result<UpdatesLetGoData, HandlerError>
where
    Tz::Offset: std::fmt::Display,
{
    let LetGo {
        account_id,
        cut,
        source_key,
        selection_token,
        dry_run,
    } = *request;
    let accounts = scoped_accounts(state, account_id).await?;
    let placed = placed_updates(state, &accounts).await?;
    let scope = Scope {
        account_id: account_id.cloned(),
        cut,
        source_key: source_key.map(str::to_string),
        list_expired: false,
    };
    let (digest, items, selection) =
        Box::pin(digest_from(state, &accounts, placed, &scope, now, tz)).await?;
    match selection_token.filter(|token| !token.is_empty()) {
        Some(expected) if expected != selection.token => {
            return Err(HandlerError::InvalidRequest(
                "This digest changed since the preview. Preview it again, then let go.".into(),
            ));
        }
        None if !dry_run => {
            return Err(HandlerError::InvalidRequest(
                "Preview first (dry_run), then let go with the preview's selection_token.".into(),
            ));
        }
        _ => {}
    }
    if selection.thread_ids.is_empty() {
        return Ok(UpdatesLetGoData {
            dry_run,
            cut_at: digest.cut.at,
            line: "Nothing to let go of in this digest.".to_string(),
            message_count: 0,
            source_count: 0,
            hidden_count: 0,
            in_todo_count: 0,
            thread_ids: Vec::new(),
            message_ids: Vec::new(),
            selection_token: selection.token,
            items: Vec::new(),
            mutation_id: None,
            undo_unavailable: false,
        });
    }
    let chosen: HashSet<MessageId> = selection.message_ids.iter().cloned().collect();
    let done = Box::pin(mode_done::let_go_updates(
        state,
        &selection.thread_ids,
        &chosen,
        dry_run,
    ))
    .await?;
    let ResponseData::ModeDone {
        items: outcomes,
        mutation_id,
        undo_unavailable,
        ..
    } = done
    else {
        return Err(HandlerError::from("unexpected response from mode done"));
    };
    let in_todo_count = outcomes
        .iter()
        .filter(|outcome| outcome.still_in.contains(&ModeKindData::Todo))
        .count();
    if !dry_run {
        record_streaks(state, &items, &selection, digest.cut.at, now).await;
    }
    Ok(UpdatesLetGoData {
        dry_run,
        cut_at: digest.cut.at,
        line: updates_digest::let_go_line(
            selection.message_ids.len(),
            selection.source_count,
            selection.hidden,
            in_todo_count,
        ),
        message_count: super::now::count(selection.message_ids.len()),
        source_count: super::now::count(selection.source_count),
        hidden_count: super::now::count(selection.hidden),
        in_todo_count: super::now::count(in_todo_count),
        thread_ids: selection.thread_ids,
        message_ids: selection.message_ids,
        selection_token: selection.token,
        items: outcomes,
        mutation_id,
        undo_unavailable,
    })
}

async fn record_streaks(
    state: &AppState,
    items: &[Item],
    selection: &updates_digest::Selection,
    cut_at: DateTime<Utc>,
    now: DateTime<Utc>,
) {
    let chosen: HashSet<&MessageId> = selection.message_ids.iter().collect();
    let mut by_account: HashMap<&AccountId, HashMap<&str, bool>> = HashMap::new();
    for item in items
        .iter()
        .filter(|item| chosen.contains(&item.message.id))
    {
        let opened = item.message.flags.contains(MessageFlags::READ);
        *by_account
            .entry(&item.message.account_id)
            .or_default()
            .entry(item.fact.source_key.as_str())
            .or_default() |= opened;
    }
    for (account, sources) in by_account {
        let sources: Vec<SourceLetGo> = sources
            .into_iter()
            .map(|(key, opened)| SourceLetGo {
                source_key: key.to_string(),
                opened,
            })
            .collect();
        if let Err(error) = state
            .store
            .record_update_let_go(account, &sources, cut_at, now)
            .await
        {
            tracing::warn!(%error, "could not count the let go toward the mute suggestion");
        }
    }
}

pub(super) async fn set_source(
    state: &AppState,
    account_id: Option<&AccountId>,
    source: &str,
    setting: UpdateSourceSettingData,
    dry_run: bool,
) -> HandlerResult {
    let source = source.trim();
    if source.is_empty() {
        return Err(HandlerError::InvalidRequest(
            "Name a source, like github.com/acme/api or an address it sends from.".into(),
        ));
    }
    let key = if source.contains('@') {
        mxr_updates::email_domain(source).unwrap_or_else(|| source.to_ascii_lowercase())
    } else {
        source.to_ascii_lowercase()
    };
    let account = match account_id {
        Some(account) => account.clone(),
        None => {
            let accounts = scoped_accounts(state, None).await?;
            match accounts.as_slice() {
                [only] => only.clone(),
                [] => return Err(HandlerError::InvalidRequest("No account is set up.".into())),
                _ => {
                    return Err(HandlerError::InvalidRequest(
                        "More than one account: name one with --account.".into(),
                    ))
                }
            }
        }
    };
    let prior_row = state.store.update_sources(&account).await?.remove(&key);
    let prior = prior_row
        .as_ref()
        .and_then(|row| UpdateSourceSettingData::parse(&row.setting))
        .unwrap_or_default();
    if !dry_run {
        state
            .store
            .set_update_source(&account, &key, setting.as_str(), Utc::now())
            .await?;
    }
    Ok(ResponseData::UpdateSource {
        change: UpdateSourceChangeData {
            dry_run,
            account_id: account,
            copy: format!("{key}: {}.", setting.effect()),
            source_key: key,
            setting,
            prior,
        },
    })
}

pub(crate) async fn warm(state: &AppState) -> bool {
    let started = std::time::Instant::now();
    let result = async {
        let accounts = scoped_accounts(state, None).await?;
        let mut total_items = 0usize;
        for account in accounts {
            let single = std::slice::from_ref(&account);
            let placed = placed_updates(state, single).await?;
            let placed = without_let_go(state, single, placed).await?;
            total_items += placed.len();
            if placed.is_empty() {
                continue;
            }
            let refs: Vec<&PlaceMessage> = placed.iter().map(|item| &item.message).collect();
            derive_or_load_facts(state, &refs, &Local, None).await?;
            let mut senders = HashSet::new();
            let mut oldest: Option<DateTime<Utc>> = None;
            for item in &placed {
                senders.insert(item.message.from_email.to_ascii_lowercase());
                oldest = Some(match oldest {
                    Some(current) => current.min(item.message.date),
                    None => item.message.date,
                });
            }
            drop(placed);
            let Some(oldest) = oldest else {
                continue;
            };
            let mut senders: Vec<String> = senders.into_iter().collect();
            senders.sort_unstable();
            let since = oldest - Duration::days(HISTORY_DAYS);
            for sender_chunk in senders.chunks(HISTORY_SENDER_BATCH) {
                let earlier: Vec<PlaceMessage> = state
                    .store
                    .recent_from_senders(&account, sender_chunk, since, HISTORY_PER_SENDER)
                    .await?
                    .into_iter()
                    .filter(|m| m.direction != "outbound")
                    .collect();
                let refs: Vec<&PlaceMessage> = earlier.iter().collect();
                derive_or_load_facts(state, &refs, &Local, None).await?;
            }
        }
        Ok::<usize, HandlerError>(total_items)
    }
    .await;
    match result {
        Ok(items) => {
            tracing::info!(
                items,
                elapsed_ms = started.elapsed().as_secs_f64() * 1000.0,
                "updates facts warmed"
            );
            true
        }
        Err(error) => {
            tracing::warn!(%error, "could not warm updates facts");
            false
        }
    }
}

pub(crate) async fn scan_messages(state: &AppState, message_ids: &[MessageId], now: DateTime<Utc>) {
    if message_ids.is_empty() {
        return;
    }
    if let Err(error) = scan(state, message_ids, now).await {
        tracing::warn!(%error, "updates scan failed");
    }
}

pub(super) async fn scan(
    state: &AppState,
    message_ids: &[MessageId],
    now: DateTime<Utc>,
) -> Result<usize, HandlerError> {
    let mut by_account: HashMap<AccountId, Vec<PlaceMessage>> = HashMap::new();
    for id in message_ids {
        if let Some(message) = state.store.place_message(id).await? {
            by_account
                .entry(message.account_id.clone())
                .or_default()
                .push(message);
        }
    }
    let mut read = 0;
    for (account, messages) in by_account {
        let kinds = AccountKinds::load(state, &account, &messages).await?;
        let updates: Vec<&PlaceMessage> = messages
            .iter()
            .filter(|m| {
                !m.is_delivery && !m.is_invite && !kinds.is_outbound(m) && kinds.has_assessment(m)
            })
            .filter(|m| kinds.classification(m).kind.to_data() == SenderKindData::PaperTrail)
            .collect();
        let facts = facts_for(state, &updates, &Local).await?;
        read += facts.len();
        for message in &updates {
            let Some(alert) = facts.get(&message.id).and_then(Alert::of_fact) else {
                continue;
            };
            if let Err(error) =
                super::alert_todos::create_on_arrival(state, message, alert, now).await
            {
                tracing::warn!(%error, "could not make an alert's to-do");
            }
        }
        for message in messages
            .iter()
            .filter(|m| m.is_delivery && !kinds.is_outbound(m))
        {
            match state
                .store
                .message_reports_delivery_problem(&message.id)
                .await
            {
                Ok(true) => {
                    if let Err(error) = super::alert_todos::create_on_arrival(
                        state,
                        message,
                        Alert::delivery_problem(),
                        now,
                    )
                    .await
                    {
                        tracing::warn!(%error, "could not make a delivery alert's to-do");
                    }
                }
                Ok(false) => {}
                Err(error) => tracing::warn!(%error, "could not read a delivery problem"),
            }
        }
    }
    Ok(read)
}
