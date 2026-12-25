use super::desk::compose_desk;
use super::display_count::count;
use super::mailbox_accounts::scoped_cached_accounts;
use super::mode_rules::{
    day_part, more_line, now_headline, overload_line, reading_fade, updates_line, EVENING_HOUR,
};
use super::modes::{inbox_modes, place_threads, InboxModes};
use super::places::Placed;
use super::todo_view::{bands, day_label, start_of_week, Waiting};
use super::turn_units::TurnUnits;
use super::{HandlerError, HandlerResult};
use crate::state::AppState;
use chrono::{DateTime, Duration, Local, TimeZone, Timelike, Utc};
use mxr_core::id::{AccountId, ThreadId};
use mxr_core::MessageFlags;
use mxr_protocol::{
    now_copy, DeskLaneKind, DeskRowData, ModeKindData, NowBreakthroughData, NowData, NowDueData,
    NowPeopleData, NowPersonData, NowReadingPickData, NowTodoData, NowUpdateSourceData,
    NowUpdatesCardData, ResponseData, ScreenerQuestionData, TodoData, TodoNextData,
    UnaccountedInboxData, UpdatesDigestData, NOW_SECTION_CAP,
};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

pub(super) struct NowSnapshot {
    pub turn: TurnUnits,
    pub due_now: Vec<TodoData>,
    pub next_surface: Option<TodoNextData>,
    pub undated: usize,
    pub inbox: InboxModes,
    pub digest: UpdatesDigestData,
    pub screener: u32,
    pub screener_account: Option<AccountId>,
    pub waiting_threads: Vec<ThreadId>,
}

impl NowSnapshot {
    pub(super) fn badge(&self) -> u32 {
        self.turn.split.total() + count(self.due_now.len())
    }

    pub(super) fn your_turn_total(&self) -> u32 {
        self.turn.split.total()
    }
}

pub(super) async fn snapshot<Tz: TimeZone>(
    state: &AppState,
    account_id: Option<&AccountId>,
    accounts: &[AccountId],
    now: DateTime<Utc>,
    tz: &Tz,
) -> Result<Arc<NowSnapshot>, HandlerError>
where
    Tz::Offset: std::fmt::Display,
{
    snapshot_inner(state, account_id, accounts, now, tz).await
}

pub(super) async fn rail_snapshot<Tz: TimeZone>(
    state: &AppState,
    account_id: Option<&AccountId>,
    accounts: &[AccountId],
    now: DateTime<Utc>,
    tz: &Tz,
) -> Result<(Arc<NowSnapshot>, u32), HandlerError>
where
    Tz::Offset: std::fmt::Display,
{
    let snapshot = snapshot_inner(state, account_id, accounts, now, tz).await?;
    let quiet =
        super::modes::quiet_count(state, snapshot.inbox.people_threads.clone(), now).await?;
    Ok((snapshot, quiet))
}

async fn snapshot_inner<Tz: TimeZone>(
    state: &AppState,
    account_id: Option<&AccountId>,
    accounts: &[AccountId],
    now: DateTime<Utc>,
    tz: &Tz,
) -> Result<Arc<NowSnapshot>, HandlerError>
where
    Tz::Offset: std::fmt::Display,
{
    let offset = now.with_timezone(tz).offset().to_string();
    let changes = state.store.change_feed().seq();
    if let Some(snapshot) =
        state
            .mode_cache
            .shared_snapshot(account_id, accounts, &offset, now.timestamp(), changes)
    {
        return Ok(snapshot);
    }

    let _snapshot_guard = state.mode_cache.lock_snapshot_build().await;
    let changes = state.store.change_feed().seq();
    if let Some(snapshot) =
        state
            .mode_cache
            .shared_snapshot(account_id, accounts, &offset, now.timestamp(), changes)
    {
        return Ok(snapshot);
    }

    let inbox_and_digest = async {
        let mut inbox = inbox_modes(state, accounts).await?;
        let scope = super::updates_digest::Scope {
            account_id: account_id.cloned(),
            ..Default::default()
        };
        let updates = std::mem::take(&mut inbox.updates);
        let digest = Box::pin(super::updates::digest_from(
            state, accounts, updates, &scope, now, tz,
        ));
        let (digest, _, _) = digest.await?;
        Ok::<_, HandlerError>((inbox, digest))
    };
    let todo_records = async {
        Ok::<_, HandlerError>(
            state
                .store
                .list_runway_todos(account_id, start_of_week(now, tz))
                .await?,
        )
    };
    let (desk, records, (inbox, digest)) = tokio::try_join!(
        compose_desk(state, account_id, now),
        todo_records,
        inbox_and_digest,
    )?;
    let records = records
        .into_iter()
        .filter(|record| record.relevant_until.is_none_or(|until| until >= now))
        .collect();
    let bands = bands(records, now, tz);
    let mut due_now = bands.now;
    due_now.sort_by_key(|todo| {
        let deadline = todo.act_by_at.or(todo.due_at);
        (!todo.overdue, deadline.is_none(), deadline)
    });
    let waiting_threads = desk
        .rows
        .iter()
        .filter(|row| row.lane == DeskLaneKind::Waiting)
        .map(|row| row.thread_id.clone())
        .collect();
    let snapshot = Arc::new(NowSnapshot {
        turn: desk.turn_units(),
        due_now,
        next_surface: bands.next_surface,
        undated: bands.whenever.len(),
        inbox,
        digest,
        screener: desk.elsewhere.screener,
        screener_account: desk.elsewhere.screener_account,
        waiting_threads,
    });
    state.mode_cache.remember_snapshot(
        account_id,
        accounts,
        &offset,
        now.timestamp(),
        changes,
        Arc::clone(&snapshot),
    );
    Ok(snapshot)
}

pub(super) async fn get_now(state: &AppState, account_id: Option<&AccountId>) -> HandlerResult {
    Ok(ResponseData::Now {
        now: now_at(state, account_id, Utc::now(), &Local).await?,
    })
}

pub(super) async fn now_at<Tz: TimeZone>(
    state: &AppState,
    account_id: Option<&AccountId>,
    now: DateTime<Utc>,
    tz: &Tz,
) -> Result<NowData, HandlerError>
where
    Tz::Offset: std::fmt::Display,
{
    let started = std::time::Instant::now();
    let accounts = scoped_cached_accounts(state, account_id).await?;
    let (snapshot, coming_up, first_run, raw_breakthroughs) = tokio::try_join!(
        snapshot(state, account_id, &accounts, now, tz),
        super::records::coming_up(state, &accounts, now, NOW_SECTION_CAP),
        super::todos::first_run(state, account_id),
        async {
            state
                .store
                .list_active_breakthroughs(&accounts, now, 10)
                .await
                .map_err(HandlerError::from)
        },
    )?;
    let asks = sender_questions(state, &snapshot, now).await?;

    let people = people_section(&snapshot, &asks, now, tz);
    let people_threads: HashSet<ThreadId> = people
        .rows
        .iter()
        .map(|item| item.row.thread_id.clone())
        .collect();
    let raw_hit_cap = raw_breakthroughs.len() >= 10;
    let breakthroughs: Vec<NowBreakthroughData> = raw_breakthroughs
        .into_iter()
        .filter(|item| !people_threads.contains(&item.importance.thread_id))
        .map(|item| NowBreakthroughData {
            account_id: item.importance.account_id,
            message_id: item.importance.message_id,
            thread_id: item.importance.thread_id,
            sender_email: item.sender_email,
            sender_name: item.sender_name,
            subject: item.subject,
            date: item.date,
            home: item.home,
            level: item.importance.level.as_str().to_string(),
            why: item.importance.reason,
            source: item.importance.source,
            model: item.importance.model,
            unread: item.unread,
        })
        .collect();
    let breakthrough_total = if !raw_hit_cap {
        count(breakthroughs.len())
    } else {
        state
            .store
            .count_active_breakthroughs(&accounts, now, &people_threads)
            .await?
            .max(count(breakthroughs.len()))
    };
    let due_soon = due_section(&snapshot);
    let updates = updates_card(&snapshot.digest);
    let evening = now.with_timezone(tz).hour() >= EVENING_HOUR;
    let reading = evening
        .then(|| reading_pick(&snapshot.inbox.reading, now))
        .flatten();
    let not_now = (!evening)
        .then(|| {
            let week = now - Duration::days(7);
            let issues = snapshot
                .inbox
                .reading
                .iter()
                .filter(|item| item.message.date >= week)
                .count();
            (issues > 0).then(|| format!("Not now: Newsletters {issues} this week"))
        })
        .flatten();

    let mut visible_threads: HashSet<ThreadId> = HashSet::new();
    for row in &snapshot.turn.rows {
        visible_threads.insert(row.thread_id.clone());
    }
    for item in &breakthroughs {
        visible_threads.insert(item.thread_id.clone());
    }
    for todo in &snapshot.due_now {
        if let Some(tid) = &todo.thread_id {
            visible_threads.insert(tid.clone());
        }
    }
    for line in snapshot
        .digest
        .needs_a_look
        .iter()
        .chain(&snapshot.digest.changed)
        .chain(&snapshot.digest.routine)
    {
        for tid in &line.thread_ids {
            visible_threads.insert(tid.clone());
        }
        if let Some(tid) = &line.latest_thread_id {
            visible_threads.insert(tid.clone());
        }
    }
    for item in &snapshot.inbox.reading {
        visible_threads.insert(item.message.thread_id.clone());
    }
    let unaccounted_summary = state
        .store
        .count_unaccounted_inbox(&accounts, &visible_threads)
        .await?;
    let unaccounted = Some(UnaccountedInboxData {
        unread_count: unaccounted_summary.unread_count,
        inbox_unread_total: unaccounted_summary.inbox_unread_total,
        sample_senders: unaccounted_summary.sample_senders,
        sample_subjects: unaccounted_summary.sample_subjects,
    });

    let item_count = count(
        breakthroughs.len()
            + people.rows.len()
            + due_soon.todos.len()
            + usize::from(updates.is_some())
            + usize::from(reading.is_some()),
    );
    let next_at = snapshot.next_surface.as_ref().map(|next| next.at);
    let empty_state = if item_count > 0 {
        None
    } else if !first_run.complete {
        Some(now_copy::NEVER_HAD_ANY.to_string())
    } else {
        let lead = Waiting::load(state, account_id, snapshot.undated)
            .await?
            .line()
            .unwrap_or_else(|| now_copy::CLEAR.to_string());
        Some(match &snapshot.next_surface {
            Some(next) => format!(
                "{lead} The next to-do shows up {} {}.",
                day_label(next.at, tz),
                next.at.with_timezone(tz).format("%H:%M")
            ),
            None => lead,
        })
    };
    let headline = now_headline(
        &day_part(now, tz),
        snapshot.your_turn_total(),
        due_soon.total,
        breakthrough_total,
    );
    tracing::debug!(
        accounts = accounts.len(),
        item_count,
        elapsed_ms = started.elapsed().as_secs_f64() * 1000.0,
        "now composed"
    );
    Ok(NowData {
        generated_at: now,
        header: now_copy::HEADER.to_string(),
        headline,
        people,
        due_soon,
        updates,
        reading,
        not_now,
        item_count,
        empty_state,
        next_at,
        first_run,
        coming_up,
        breakthroughs,
        breakthrough_total,
        unaccounted,
    })
}

async fn sender_questions(
    state: &AppState,
    snapshot: &NowSnapshot,
    now: DateTime<Utc>,
) -> Result<HashMap<ThreadId, ScreenerQuestionData>, HandlerError> {
    let mut by_account: HashMap<AccountId, Vec<ThreadId>> = HashMap::new();
    for row in snapshot.turn.rows.iter().take(NOW_SECTION_CAP) {
        by_account
            .entry(row.account_id.clone())
            .or_default()
            .push(row.thread_id.clone());
    }
    let mut asks = HashMap::new();
    for (account, threads) in by_account {
        for placement in place_threads(state, &account, &threads, now).await? {
            if let Some(question) = placement.data.new_sender {
                asks.insert(placement.data.thread_id, question);
            }
        }
    }
    Ok(asks)
}

fn people_section<Tz: TimeZone>(
    snapshot: &NowSnapshot,
    asks: &HashMap<ThreadId, ScreenerQuestionData>,
    now: DateTime<Utc>,
    tz: &Tz,
) -> NowPeopleData
where
    Tz::Offset: std::fmt::Display,
{
    let total = snapshot.your_turn_total();
    let rows: Vec<NowPersonData> = snapshot
        .turn
        .rows
        .iter()
        .take(NOW_SECTION_CAP)
        .map(|row| {
            let new_sender = asks.get(&row.thread_id).cloned();
            NowPersonData {
                why: person_reason(row, new_sender.is_some(), now, tz),
                row: row.clone(),
                new_sender,
            }
        })
        .collect();
    NowPeopleData {
        more_line: more_line(total, rows.len(), ModeKindData::Messages),
        overload_line: overload_line(snapshot.turn.split, rows.len()),
        rows,
        total,
        split: snapshot.turn.split,
    }
}

fn person_reason<Tz: TimeZone>(
    row: &DeskRowData,
    new_sender: bool,
    now: DateTime<Utc>,
    tz: &Tz,
) -> String
where
    Tz::Offset: std::fmt::Display,
{
    let who = row
        .counterparty_name
        .as_deref()
        .filter(|name| !name.trim().is_empty())
        .unwrap_or(&row.counterparty_email);
    lane_reason(row.lane, who, new_sender, &since_label(row.since, now, tz))
}

fn lane_reason(lane: DeskLaneKind, who: &str, new_sender: bool, since: &str) -> String {
    if new_sender {
        return "a new sender, not placed yet".to_string();
    }
    match lane {
        DeskLaneKind::Owed | DeskLaneKind::Due => format!("your turn since {since}"),
        DeskLaneKind::Waiting => format!("waiting on {who} since {since}"),
        DeskLaneKind::PeopleNew => format!("new from {who} since {since}"),
    }
}

fn since_label<Tz: TimeZone>(since: DateTime<Utc>, now: DateTime<Utc>, tz: &Tz) -> String
where
    Tz::Offset: std::fmt::Display,
{
    let then = since.with_timezone(tz);
    let days = (now.with_timezone(tz).date_naive() - then.date_naive()).num_days();
    match days {
        ..=0 => "earlier today".to_string(),
        1 => "yesterday".to_string(),
        2..=6 => then.format("%A").to_string(),
        _ => then.format("%-d %b").to_string(),
    }
}

fn due_section(snapshot: &NowSnapshot) -> NowDueData {
    let total = count(snapshot.due_now.len());
    let todos: Vec<NowTodoData> = snapshot
        .due_now
        .iter()
        .take(NOW_SECTION_CAP)
        .map(|todo| NowTodoData {
            why: todo.when_label.clone(),
            todo: todo.clone(),
        })
        .collect();
    NowDueData {
        more_line: more_line(total, todos.len(), ModeKindData::Todo),
        todos,
        total,
    }
}

fn updates_card(digest: &UpdatesDigestData) -> Option<NowUpdatesCardData> {
    let all: Vec<_> = digest
        .needs_a_look
        .iter()
        .chain(&digest.changed)
        .chain(&digest.routine)
        .collect();
    if all.is_empty() || (digest.message_count == 0 && digest.needs_a_look.is_empty()) {
        return None;
    }
    let lines: Vec<_> = digest
        .needs_a_look
        .iter()
        .chain(&digest.changed)
        .take(NOW_SECTION_CAP)
        .cloned()
        .collect();
    let routine: u32 = digest.routine.iter().map(|line| line.count).sum();
    let other_lines = digest.needs_a_look.len() + digest.changed.len() - lines.len();
    let more_line = match (other_lines, routine) {
        (0, 0) => None,
        (0, routine) => Some(format!("+{routine} routine")),
        (more, 0) => Some(format!("+{more} more")),
        (more, routine) => Some(format!("+{more} more, {routine} routine")),
    };
    let mut ranked: Vec<NowUpdateSourceData> = Vec::new();
    for line in &all {
        if line.sender_email.is_empty() {
            continue;
        }
        match ranked
            .iter_mut()
            .find(|s| s.sender_email == line.sender_email)
        {
            Some(source) => source.count += line.count,
            None => ranked.push(NowUpdateSourceData {
                sender_email: line.sender_email.clone(),
                sender_name: Some(line.source_name.clone()),
                count: line.count,
            }),
        }
    }
    ranked.sort_by(|a, b| {
        b.count
            .cmp(&a.count)
            .then_with(|| a.sender_email.cmp(&b.sender_email))
    });
    ranked.truncate(NOW_SECTION_CAP);
    let names: Vec<String> = ranked
        .iter()
        .filter_map(|source| source.sender_name.clone())
        .collect();
    let mut seen = HashSet::new();
    let thread_ids = all
        .iter()
        .flat_map(|line| line.thread_ids.iter().cloned())
        .filter(|thread| seen.insert(thread.clone()))
        .collect();
    Some(NowUpdatesCardData {
        line: updates_line(digest.message_count, digest.source_count, &names),
        since: digest.cut.at,
        thread_ids,
        message_count: digest.message_count,
        source_count: digest.source_count,
        top_sources: ranked,
        early: false,
        title: digest.cut.title.clone(),
        cut_label: digest.cut.label.clone(),
        headline: digest.headline.clone(),
        lines,
        more_line,
        selection_token: digest.selection_token.clone(),
        let_go_line: digest.let_go_line.clone(),
    })
}

fn reading_pick(reading: &[Placed], now: DateTime<Utc>) -> Option<NowReadingPickData> {
    struct Source<'a> {
        read: usize,
        total: usize,
        newest_unread: Option<&'a Placed>,
        dates: Vec<DateTime<Utc>>,
    }
    let mut sources: HashMap<String, Source<'_>> = HashMap::new();
    for item in reading {
        let source = sources
            .entry(item.message.from_email.to_ascii_lowercase())
            .or_insert(Source {
                read: 0,
                total: 0,
                newest_unread: None,
                dates: Vec::new(),
            });
        source.total += 1;
        source.dates.push(item.message.date);
        if item.message.flags.contains(MessageFlags::READ) {
            source.read += 1;
        } else if source.newest_unread.is_none() {
            source.newest_unread = Some(item);
        }
    }
    let (source, item) = sources
        .into_values()
        .filter_map(|source| {
            let item = source.newest_unread?;
            let fade = reading_fade(source.dates.clone());
            (item.message.date >= now - fade).then_some((source, item))
        })
        .max_by(|(a, a_item), (b, b_item)| {
            (a.read * b.total)
                .cmp(&(b.read * a.total))
                .then(a.read.cmp(&b.read))
                .then(a_item.message.date.cmp(&b_item.message.date))
        })?;
    let message = &item.message;
    let name = message
        .from_name
        .clone()
        .filter(|name| !name.trim().is_empty());
    let label = name.clone().unwrap_or_else(|| message.from_email.clone());
    let why = if source.read == 0 {
        format!("the newest from {label}")
    } else {
        format!(
            "you've read {} of the {} from {label} in your inbox",
            source.read, source.total
        )
    };
    Some(NowReadingPickData {
        account_id: message.account_id.clone(),
        message_id: message.id.clone(),
        thread_id: message.thread_id.clone(),
        sender_email: message.from_email.to_ascii_lowercase(),
        sender_name: name,
        subject: message.subject.clone(),
        date: message.date,
        why,
    })
}

#[cfg(test)]
mod reason_tests {
    use super::*;
    use chrono::FixedOffset;

    fn at(day: u32, hour: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 10, day, hour, 0, 0).unwrap()
    }

    #[test]
    fn since_is_today_yesterday_a_weekday_then_a_date() {
        let utc = FixedOffset::east_opt(0).unwrap();
        let now = at(16, 12);
        assert_eq!(since_label(at(16, 1), now, &utc), "earlier today");
        assert_eq!(since_label(at(15, 23), now, &utc), "yesterday");
        assert_eq!(since_label(at(14, 9), now, &utc), "Wednesday");
        assert_eq!(since_label(at(10, 9), now, &utc), "Saturday");
        assert_eq!(since_label(at(9, 9), now, &utc), "9 Oct");
    }
}
