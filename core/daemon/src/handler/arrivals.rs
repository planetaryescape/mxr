use super::mailbox_accounts::scoped_accounts;
use super::mode_rules::age_label;
use super::{HandlerError, HandlerResult};
use crate::state::AppState;
use chrono::{DateTime, Duration, Local, NaiveTime, TimeZone, Utc};
use mxr_core::id::{AccountId, MessageId, ThreadId};
use mxr_protocol::{
    arrivals_copy, ArrivalBucketData, ArrivalCountData, ArrivalItemData, ArrivalListData,
    ArrivalsData, CorrectionData, ModeKindData, MoveChoiceData, MoveOutcomeData, NotSureData,
    Request, ResponseData, SenderKindData,
};
use mxr_store::{ArrivalRow, Correction, NewCorrection, ScreenerDisposition};
use std::collections::HashMap;

pub(crate) use super::arrival_placement::place_pending;
pub(super) use super::arrival_placement::{modes_changed, place_message};
use super::arrival_placement::{place_all, PLACE_BATCH};
use super::mail_kind;
pub(crate) const ARRIVAL_MODES_MAX: usize = 200;
const SAME_VISIT_SECS: i64 = 60;
const SENDER_UNDO_WINDOW_SECS: i64 = 10 * 60;
pub(super) async fn effective_rows(
    state: &AppState,
    mut rows: Vec<ArrivalRow>,
) -> Result<Vec<ArrivalRow>, HandlerError> {
    let mut accounts: HashMap<AccountId, Vec<(MessageId, ThreadId, bool)>> = HashMap::new();
    for row in &rows {
        accounts.entry(row.account_id.clone()).or_default().push((
            row.message_id.clone(),
            row.thread_id.clone(),
            row.effective == "spam",
        ));
    }
    let mut placements = HashMap::new();
    for (account, wanted) in accounts {
        for batch in wanted.chunks(PLACE_BATCH as usize) {
            for placement in place_all(state, &account, batch).await?.placements {
                placements.insert(placement.message_id.clone(), placement);
            }
        }
    }
    for row in &mut rows {
        if let Some(placement) = placements.remove(&row.message_id) {
            row.effective = placement.mode;
            row.reason = Some(placement.reason);
            row.rule = Some(placement.rule);
            row.not_sure = placement.not_sure;
        } else {
            row.effective = "sorting".into();
            row.reason = Some("Still sorting".into());
            row.rule = None;
            row.not_sure = None;
            row.moved = false;
        }
    }
    Ok(rows)
}

async fn effective_window(
    state: &AppState,
    accounts: &[AccountId],
    since: DateTime<Utc>,
    until: DateTime<Utc>,
    bucket: Option<ArrivalBucketData>,
    limit: usize,
) -> Result<(Vec<ArrivalRow>, u32, mxr_store::ArrivalCounts), HandlerError> {
    let _sorting = state.rule_mutation_gate.lock().await;
    let mut cursor: Option<(i64, String)> = None;
    let mut counts = mxr_store::ArrivalCounts::default();
    let mut selected = Vec::new();
    let mut total = 0u32;
    loop {
        let rows = state
            .store
            .arrival_window_page(
                accounts,
                since,
                until,
                cursor.as_ref().map(|(at, id)| (*at, id.as_str())),
            )
            .await?;
        let Some(last) = rows.last() else {
            break;
        };
        cursor = Some((
            last.first_seen_at.timestamp(),
            last.message_id.as_str().clone(),
        ));
        for row in effective_rows(state, rows).await? {
            counts.total += 1;
            *counts.by_mode.entry(row.effective.clone()).or_default() += 1;
            counts.also_todo += u32::from(row.also_todo);
            counts.also_archive += u32::from(row.also_archive);
            let matches = match bucket {
                None => true,
                Some(ArrivalBucketData::Todo) => row.also_todo,
                Some(ArrivalBucketData::Archive) => row.also_archive,
                Some(bucket) => row.effective == bucket.id(),
            };
            if matches {
                total += 1;
                if limit > 0 {
                    selected.push(row);
                }
            }
        }
        selected.sort_by(|a, b| {
            (b.first_seen_at, b.date, b.message_id.as_str()).cmp(&(
                a.first_seen_at,
                a.date,
                a.message_id.as_str(),
            ))
        });
        selected.truncate(limit);
    }
    Ok((selected, total, counts))
}

async fn replace_sender(
    state: &AppState,
    account_id: &AccountId,
    sender_email: &str,
) -> Result<(), HandlerError> {
    let rows = state
        .store
        .arrivals_from_sender(account_id, sender_email)
        .await?;
    replace(state, account_id, rows).await
}

pub(super) async fn replace(
    state: &AppState,
    account_id: &AccountId,
    rows: Vec<(MessageId, ThreadId)>,
) -> Result<(), HandlerError> {
    if rows.is_empty() {
        return Ok(());
    }
    let wanted: Vec<(MessageId, ThreadId, bool)> = rows
        .into_iter()
        .map(|(message, thread)| (message, thread, false))
        .collect();
    let now_modes: Vec<(MessageId, Option<String>)> = place_all(state, account_id, &wanted)
        .await?
        .placements
        .into_iter()
        .map(|placement| (placement.message_id, Some(placement.mode)))
        .collect();
    state.store.set_arrival_now_modes(&now_modes).await?;
    Ok(())
}

fn window_keys(account_id: Option<&AccountId>) -> (String, String) {
    let scope = account_id.map_or_else(|| "arrivals".to_string(), |a| format!("arrivals:{a}"));
    (format!("{scope}:visit"), format!("{scope}:since"))
}

pub(super) fn start_of_day<Tz: TimeZone>(now: DateTime<Utc>, tz: &Tz) -> DateTime<Utc> {
    let local = now.with_timezone(tz);
    tz.from_local_datetime(&local.date_naive().and_time(NaiveTime::MIN))
        .earliest()
        .map_or_else(
            || now - Duration::hours(24),
            |start| start.with_timezone(&Utc),
        )
}

async fn window<Tz: TimeZone>(
    state: &AppState,
    account_id: Option<&AccountId>,
    mark_seen: bool,
    now: DateTime<Utc>,
    tz: &Tz,
) -> Result<DateTime<Utc>, HandlerError> {
    let (visit_key, since_key) = window_keys(account_id);
    let last_visit = state.store.mode_last_viewed(&visit_key).await?;
    let lapsed = last_visit.is_some_and(|at| (now - at).num_seconds() >= SAME_VISIT_SECS);
    if mark_seen && (last_visit.is_none() || lapsed) {
        if let Some(last_visit) = last_visit {
            state.store.set_mode_viewed(&since_key, last_visit).await?;
        }
        state.store.set_mode_viewed(&visit_key, now).await?;
    }
    let stored = state.store.mode_last_viewed(&since_key).await?;
    let since = match (mark_seen, lapsed, last_visit, stored) {
        (false, true, Some(last_visit), _) => Some(last_visit),
        (_, _, _, stored) => stored,
    };
    let since = match since {
        Some(since) => since.max(now - Duration::hours(24)),
        None => start_of_day(now, tz),
    };
    Ok(since.min(now))
}

fn since_label<Tz: TimeZone>(since: DateTime<Utc>, now: DateTime<Utc>, tz: &Tz) -> String
where
    Tz::Offset: std::fmt::Display,
{
    let local = since.with_timezone(tz);
    let today = now.with_timezone(tz).date_naive();
    if local.date_naive() == today {
        local.format("%H:%M").to_string()
    } else if today.pred_opt() == Some(local.date_naive()) {
        format!("yesterday {}", local.format("%H:%M"))
    } else {
        local.format("%a %H:%M").to_string()
    }
}

fn until_of(now: DateTime<Utc>) -> DateTime<Utc> {
    now + Duration::seconds(1)
}

pub(super) async fn handle(state: &AppState, req: &Request) -> HandlerResult {
    match req {
        Request::GetArrivals {
            account_id,
            mark_seen,
            since,
        } => get_arrivals(state, account_id.as_ref(), *mark_seen, *since).await,
        Request::ListArrivals {
            account_id,
            bucket,
            since,
            until,
            limit,
        } => list_arrivals(state, account_id.as_ref(), *bucket, *since, *until, *limit).await,
        Request::GetArrivalModes { message_ids } => get_arrival_modes(state, message_ids).await,
        Request::MoveMessage {
            message_id,
            mode,
            sender,
            dry_run,
            source,
        } => {
            Box::pin(move_message(
                state,
                MoveRequest {
                    message_id,
                    mode: *mode,
                    sender: *sender,
                    dry_run: *dry_run,
                    source: source.as_deref(),
                },
            ))
            .await
        }
        Request::UndoMove { correction_id } => Box::pin(undo_move(state, *correction_id)).await,
        Request::ListCorrections { account_id, limit } => {
            list_corrections(state, account_id.as_ref(), *limit).await
        }
        _ => Err(HandlerError::from(format!(
            "not an arrivals request: {}",
            super::request_kind(req)
        ))),
    }
}

pub(super) async fn get_arrivals(
    state: &AppState,
    account_id: Option<&AccountId>,
    mark_seen: bool,
    since: Option<DateTime<Utc>>,
) -> HandlerResult {
    Ok(ResponseData::Arrivals {
        arrivals: arrivals_at(state, account_id, mark_seen, since, Utc::now(), &Local).await?,
    })
}

pub(super) async fn arrivals_at<Tz: TimeZone>(
    state: &AppState,
    account_id: Option<&AccountId>,
    mark_seen: bool,
    open_since: Option<DateTime<Utc>>,
    now: DateTime<Utc>,
    tz: &Tz,
) -> Result<ArrivalsData, HandlerError>
where
    Tz::Offset: std::fmt::Display,
{
    let started = std::time::Instant::now();
    let accounts = scoped_accounts(state, account_id).await?;
    for account in &accounts {
        place_pending(state, account).await?;
    }
    let since = match open_since.filter(|_| !mark_seen) {
        Some(open) => open.clamp(now - Duration::hours(24), now),
        None => window(state, account_id, mark_seen, now, tz).await?,
    };
    let until = until_of(now);
    let label = since_label(since, now, tz);
    let (_, _, counts) = effective_window(state, &accounts, since, until, None, 0).await?;

    let line_counts: Vec<ArrivalCountData> = ArrivalBucketData::ALL
        .into_iter()
        .filter_map(|bucket| {
            let count = counts.by_mode.get(bucket.id()).copied().unwrap_or(0);
            (count > 0).then(|| ArrivalCountData {
                bucket,
                count,
                label: bucket.label(count),
            })
        })
        .collect();
    let known: u32 = line_counts.iter().map(|c| c.count).sum();
    let unplaced = counts.total.saturating_sub(known);
    let also: Vec<ArrivalCountData> = [
        (ArrivalBucketData::Todo, counts.also_todo),
        (ArrivalBucketData::Archive, counts.also_archive),
    ]
    .into_iter()
    .filter(|(_, count)| *count > 0)
    .map(|(bucket, count)| ArrivalCountData {
        bucket,
        count,
        label: match bucket {
            ArrivalBucketData::Todo => format!("{count} in Todos"),
            _ => format!("{count} in Records"),
        },
    })
    .collect();
    let latest_at = state.store.latest_arrival_at(&accounts).await?;
    let sorting = counts.by_mode.get("sorting").copied().unwrap_or(0);

    let line = if counts.total == 0 {
        match latest_at {
            Some(latest) => format!(
                "Nothing new since {label}. Latest mail {} ago.",
                age_label(latest, now)
            ),
            None => format!("Nothing new since {label}."),
        }
    } else {
        let mut parts: Vec<String> = line_counts.iter().map(|c| c.label.clone()).collect();
        if unplaced > 0 {
            parts.push(format!("{unplaced} not placed"));
        }
        let mut line = format!(
            "Since {label}: {} arrived. {}.",
            counts.total,
            parts.join(" · ")
        );
        if !also.is_empty() {
            let also_parts: Vec<&str> = also.iter().map(|c| c.label.as_str()).collect();
            line.push_str(&format!(" Also {}.", also_parts.join(", ")));
        }
        line
    };
    let clear_line = (counts.total > 0 && sorting == 0 && unplaced == 0).then(|| {
        if counts.total == 1 {
            format!("Clear. The 1 email since {label} is accounted for.")
        } else {
            format!(
                "Clear. All {} emails since {label} are accounted for.",
                counts.total
            )
        }
    });

    let not_sure = not_sure_today(state, &accounts, now, tz).await?;
    let not_sure_pending_total = state
        .store
        .count_pending_not_sure_arrivals(&accounts, now - Duration::days(14), until)
        .await?
        .max(u32::try_from(not_sure.len()).unwrap_or(u32::MAX));
    let not_sure_line = match not_sure.len() {
        0 => None,
        1 => Some("1 email I wasn't sure about. Where should it go?".to_string()),
        n => Some(format!(
            "{n} emails I wasn't sure about. Where should these go?"
        )),
    };
    let track_record = track_record(state, &accounts, now).await?;
    tracing::debug!(
        accounts = accounts.len(),
        total = counts.total,
        elapsed_ms = started.elapsed().as_secs_f64() * 1000.0,
        "arrivals composed"
    );
    let ResponseData::ClassifyReport { report } =
        super::classifier_report::report(state, account_id, 1000).await?
    else {
        return Err(HandlerError::from(
            "unexpected classifier report".to_string(),
        ));
    };
    Ok(ArrivalsData {
        classification_report: Some(report),
        generated_at: now,
        since,
        until,
        since_label: label,
        total: counts.total,
        counts: line_counts,
        also,
        line,
        clear_line,
        latest_at,
        not_sure_hint: (!not_sure.is_empty()).then(|| arrivals_copy::NOT_SURE_HINT.to_string()),
        not_sure,
        not_sure_pending_total,
        not_sure_line,
        track_record,
        never_bury: arrivals_copy::NEVER_BURY.to_string(),
    })
}

async fn not_sure_today<Tz: TimeZone>(
    state: &AppState,
    accounts: &[AccountId],
    now: DateTime<Utc>,
    tz: &Tz,
) -> Result<Vec<NotSureData>, HandlerError> {
    let rows = state
        .store
        .not_sure_arrivals(accounts, start_of_day(now, tz), until_of(now))
        .await?;
    let rows = effective_rows(state, rows).await?;
    Ok(rows
        .into_iter()
        .take(arrivals_copy::NOT_SURE_DAILY_CAP)
        .filter(|row| !row.answered && row.not_sure.is_some())
        .filter_map(|row| {
            let mode = ModeKindData::parse(&row.effective)?;
            let name = row
                .from_name
                .clone()
                .filter(|name| !name.trim().is_empty())
                .unwrap_or_else(|| row.sender_email.clone());
            Some(NotSureData {
                line: if row.not_sure.as_deref() == Some("fallback") {
                    format!(
                        "{name}: {}",
                        row.reason.as_deref().unwrap_or("No rule decided")
                    )
                } else {
                    format!(
                        "{name} copied you on \"{}\". {} for now.",
                        row.subject.trim(),
                        mode.name()
                    )
                },
                account_id: row.account_id,
                message_id: row.message_id,
                thread_id: row.thread_id,
                sender_email: row.sender_email,
                sender_name: row.from_name.filter(|name| !name.trim().is_empty()),
                subject: row.subject,
                mode,
                choices: MoveChoiceData::all(),
            })
        })
        .collect())
}

async fn track_record(
    state: &AppState,
    accounts: &[AccountId],
    now: DateTime<Utc>,
) -> Result<Option<String>, HandlerError> {
    if !state.store.has_moves(accounts).await? {
        return Ok(None);
    }
    let week = now - Duration::days(7);
    let counts = state
        .store
        .arrival_counts(accounts, week, until_of(now))
        .await?;
    let sorted = counts
        .total
        .saturating_sub(counts.by_mode.get("sorting").copied().unwrap_or(0));
    let moved = state.store.count_moves_since(accounts, week).await?;
    let emails = if sorted == 1 { "email" } else { "emails" };
    Ok(Some(format!(
        "Last week mxr sorted {sorted} {emails}; you moved {moved}."
    )))
}

fn bucket_of(effective: &str) -> ArrivalBucketData {
    ArrivalBucketData::parse(effective).unwrap_or(ArrivalBucketData::Sorting)
}

fn chip(bucket: ArrivalBucketData, reason: Option<&str>, moved: bool) -> String {
    match bucket {
        ArrivalBucketData::Spam => "In Spam".to_string(),
        ArrivalBucketData::Trash => "In Trash".to_string(),
        ArrivalBucketData::ScreenedOut => "Screened out".to_string(),
        ArrivalBucketData::Sorting => "Still sorting".to_string(),
        _ => {
            let name = bucket.mode().map_or("", ModeKindData::name);
            let reason = if moved {
                Some("you moved this email")
            } else {
                reason
            };
            match reason {
                Some(reason) => format!("→ {name} · {reason}"),
                None => format!("→ {name}"),
            }
        }
    }
}

fn item(row: ArrivalRow) -> ArrivalItemData {
    let bucket = bucket_of(&row.effective);
    let arrived_in = row
        .mode
        .as_deref()
        .map_or(ArrivalBucketData::Sorting, bucket_of);
    let reason = if row.moved {
        Some("you moved this email".to_string())
    } else {
        row.reason.clone()
    };
    ArrivalItemData {
        chip: chip(bucket, reason.as_deref(), row.moved),
        account_id: row.account_id,
        message_id: row.message_id,
        thread_id: row.thread_id,
        sender_email: row.sender_email,
        sender_name: row.from_name.filter(|name| !name.trim().is_empty()),
        subject: row.subject,
        date: row.date,
        first_seen_at: row.first_seen_at,
        arrived_in,
        bucket,
        reason,
        moved: row.moved,
        not_sure: row.not_sure.is_some(),
        unread: row.unread,
        also_todo: row.also_todo,
        also_archive: row.also_archive,
    }
}

pub(super) async fn list_arrivals(
    state: &AppState,
    account_id: Option<&AccountId>,
    bucket: Option<ArrivalBucketData>,
    since: Option<DateTime<Utc>>,
    until: Option<DateTime<Utc>>,
    limit: u32,
) -> HandlerResult {
    let now = Utc::now();
    let accounts = scoped_accounts(state, account_id).await?;
    let since = match since {
        Some(since) => since,
        None => window(state, account_id, false, now, &Local).await?,
    };
    let until = until.unwrap_or_else(|| until_of(now));
    if until <= since {
        return Err(HandlerError::InvalidRequest(
            "until must be after since".into(),
        ));
    }
    let (rows, total, _) = effective_window(
        state,
        &accounts,
        since,
        until,
        bucket,
        limit.clamp(1, 1000) as usize,
    )
    .await?;
    Ok(ResponseData::ArrivalList {
        list: ArrivalListData {
            since,
            until,
            bucket,
            total,
            items: rows.into_iter().map(item).collect(),
        },
    })
}

pub(super) async fn get_arrival_modes(
    state: &AppState,
    message_ids: &[MessageId],
) -> HandlerResult {
    if message_ids.len() > ARRIVAL_MODES_MAX {
        return Err(HandlerError::InvalidRequest(format!(
            "at most {ARRIVAL_MODES_MAX} emails at once"
        )));
    }
    let _sorting = state.rule_mutation_gate.lock().await;
    let mut by_id: HashMap<MessageId, ArrivalRow> =
        effective_rows(state, state.store.arrivals_by_ids(message_ids).await?)
            .await?
            .into_iter()
            .map(|row| (row.message_id.clone(), row))
            .collect();
    Ok(ResponseData::ArrivalModes {
        items: message_ids
            .iter()
            .filter_map(|id| by_id.remove(id))
            .map(item)
            .collect(),
    })
}

const fn sender_kind_for(mode: ModeKindData) -> Option<SenderKindData> {
    match mode {
        ModeKindData::Messages => Some(SenderKindData::People),
        ModeKindData::Updates => Some(SenderKindData::PaperTrail),
        ModeKindData::Reading => Some(SenderKindData::Reading),
        ModeKindData::Todo | ModeKindData::Archive => None,
    }
}

pub(super) const fn bucket_for_kind(kind: SenderKindData) -> ArrivalBucketData {
    match kind {
        SenderKindData::People => ArrivalBucketData::Messages,
        SenderKindData::Reading => ArrivalBucketData::Reading,
        SenderKindData::PaperTrail => ArrivalBucketData::Updates,
        SenderKindData::ScreenedOut => ArrivalBucketData::ScreenedOut,
    }
}

async fn current_bucket(
    state: &AppState,
    account_id: &AccountId,
    message_id: &MessageId,
    thread_id: &ThreadId,
) -> Result<(ArrivalBucketData, Option<ArrivalRow>), HandlerError> {
    let row = effective_rows(
        state,
        state
            .store
            .arrivals_by_ids(std::slice::from_ref(message_id))
            .await?,
    )
    .await?
    .pop();
    if let Some(row) = row.as_ref().filter(|row| row.mode.is_some()) {
        return Ok((bucket_of(&row.effective), Some(row.clone())));
    }
    let placed = place_all(
        state,
        account_id,
        &[(message_id.clone(), thread_id.clone(), false)],
    )
    .await?;
    let bucket = placed
        .placements
        .first()
        .map_or(ArrivalBucketData::Sorting, |p| bucket_of(&p.mode));
    Ok((bucket, row))
}

pub(super) struct MoveRequest<'a> {
    pub message_id: &'a MessageId,
    pub mode: ModeKindData,
    pub sender: bool,
    pub dry_run: bool,
    pub source: Option<&'a str>,
}

pub(super) async fn move_message(state: &AppState, request: MoveRequest<'_>) -> HandlerResult {
    let _sorting = state.rule_mutation_gate.lock().await;
    let MoveRequest {
        message_id,
        mode,
        sender,
        dry_run,
        source,
    } = request;
    let source = match source.map(str::trim).filter(|s| !s.is_empty()) {
        None => if sender { "sender" } else { "move" }.to_string(),
        Some("not_sure") => "not_sure".to_string(),
        Some(other) => {
            return Err(HandlerError::InvalidRequest(format!(
                "unknown source `{other}`; use not_sure or leave it out"
            )))
        }
    };
    let envelope = state
        .store
        .get_envelope(message_id)
        .await?
        .ok_or_else(|| HandlerError::InvalidRequest(format!("No message {message_id}.")))?;
    let account_id = envelope.account_id.clone();
    let sender_email = envelope.from.email.trim().to_ascii_lowercase();
    let (from, row) = current_bucket(state, &account_id, message_id, &envelope.thread_id).await?;
    let now = Utc::now();
    let outcome = |copy: String,
                   ask_sender: Option<String>,
                   correction_id: Option<i64>,
                   aspect_id: Option<String>| MoveOutcomeData {
        account_id: account_id.clone(),
        message_id: message_id.clone(),
        thread_id: envelope.thread_id.clone(),
        sender_email: sender_email.clone(),
        from,
        to: mode,
        sender,
        dry_run,
        hint: ask_sender
            .is_some()
            .then(|| arrivals_copy::MOVE_HINT.to_string()),
        copy,
        ask_sender,
        correction_id,
        aspect_id,
    };
    let correction = |scope: &str| NewCorrection {
        account_id: account_id.clone(),
        scope: scope.to_string(),
        message_id: Some(message_id.clone()),
        sender_email: sender_email.clone(),
        from_mode: from.id().to_string(),
        to_mode: mode.id().to_string(),
        rule: row.as_ref().and_then(|row| row.rule.clone()),
        source: source.clone(),
        created_at: now,
        prior_moved_to: None,
        prior_moved_at: None,
        prior_disposition: None,
        prior_decided_at: None,
        aspect_id: None,
        profile_json: None,
    };

    if sender {
        let kind = sender_kind_for(mode).ok_or_else(|| {
            HandlerError::InvalidRequest(
                "A sender's mail can go to Messages, Notices or Newsletters.".into(),
            )
        })?;
        if dry_run {
            return Ok(moved(outcome(
                format!(
                    "Would send all mail from {sender_email} to {}.",
                    mode.name()
                ),
                None,
                None,
                None,
            )));
        }
        let prior_decision = state
            .store
            .get_screener_decision(&account_id, &sender_email)
            .await?;
        let prior = prior_decision
            .as_ref()
            .map(|decision| decision.disposition.as_db_str().to_string())
            .unwrap_or_default();
        super::places::apply_sender_kind(state, &account_id, &sender_email, Some(kind), None)
            .await?;
        let id = state
            .store
            .insert_correction(&NewCorrection {
                prior_disposition: Some(prior),
                prior_decided_at: prior_decision.map(|decision| decision.decided_at),
                ..correction("sender")
            })
            .await?;
        state
            .store
            .supersede_sender_moves(&account_id, &sender_email, id)
            .await?;
        replace_sender(state, &account_id, &sender_email).await?;
        modes_changed(state, &account_id);
        return Ok(moved(outcome(
            format!("All mail from {sender_email} goes to {}.", mode.name()),
            None,
            Some(id),
            None,
        )));
    }

    match mode {
        ModeKindData::Messages | ModeKindData::Updates | ModeKindData::Reading => {
            let to = ArrivalBucketData::from_mode(mode);
            let in_two = state
                .store
                .assessments_for_messages(
                    &account_id,
                    mxr_core::assessment::CLASSIFIER_POLICY_VERSION,
                    std::slice::from_ref(message_id),
                )
                .await?
                .get(message_id)
                .is_some_and(|stored| stored.also.is_some());
            let moved_copy = if from == to {
                format!("Now only in {}.", mode.name())
            } else {
                format!("Moved to {}.", mode.name())
            };
            if from == to && !in_two {
                if source == "not_sure" && !dry_run {
                    state.store.ensure_arrival(message_id).await?;
                    let profile_json =
                        email_profile(state, &account_id, message_id, &envelope.thread_id).await;
                    let id = state
                        .store
                        .insert_correction(&NewCorrection {
                            profile_json,
                            ..correction("email")
                        })
                        .await?;
                    modes_changed(state, &account_id);
                    return Ok(moved(outcome(
                        format!("Kept in {}.", mode.name()),
                        None,
                        Some(id),
                        None,
                    )));
                }
                return Ok(moved(outcome(
                    format!("Already in {}.", mode.name()),
                    None,
                    None,
                    None,
                )));
            }
            if dry_run {
                return Ok(moved(outcome(
                    if from == to {
                        format!("Would keep only in {}.", mode.name())
                    } else {
                        format!("Would move to {}.", mode.name())
                    },
                    None,
                    None,
                    None,
                )));
            }
            state.store.ensure_arrival(message_id).await?;
            let prior = state
                .store
                .arrivals_by_ids(std::slice::from_ref(message_id))
                .await?
                .pop();
            let (prior_moved_to, prior_moved_at) = prior
                .map(|row| (row.moved_to, row.moved_at))
                .unwrap_or_default();
            let profile_json =
                email_profile(state, &account_id, message_id, &envelope.thread_id).await;
            state
                .store
                .set_arrival_move(message_id, Some(mode.id()), Some(now))
                .await?;
            let id = state
                .store
                .insert_correction(&NewCorrection {
                    prior_moved_to,
                    prior_moved_at,
                    profile_json,
                    ..correction("email")
                })
                .await?;
            modes_changed(state, &account_id);
            Ok(moved(outcome(
                moved_copy,
                Some(format!(
                    "{} ({})",
                    arrivals_copy::ALWAYS_FOR_SENDER,
                    mxr_keymap::guide_key("modes.move-sender").unwrap_or_else(|| "P".into())
                )),
                Some(id),
                None,
            )))
        }
        ModeKindData::Todo => {
            let title = envelope.subject.trim();
            let title = if title.is_empty() {
                "Follow up on this email"
            } else {
                title
            };
            let _one_at_a_time = state.acquire_todo_move(message_id).await;
            if state
                .store
                .open_todo_for_message(message_id)
                .await?
                .is_some()
            {
                return Ok(moved(outcome(
                    "Already in Todos.".to_string(),
                    None,
                    None,
                    None,
                )));
            }
            let response =
                super::todos::create(state, message_id, title, None, None, None, dry_run).await?;
            let todo_id = match response {
                ResponseData::TodoChange { change } => {
                    change.changed.first().map(|todo| todo.id.clone())
                }
                _ => None,
            };
            aspect_move(
                state,
                AspectMove {
                    account_id: &account_id,
                    message_id,
                    dry_run,
                    aspect_id: todo_id,
                    correction: correction("email"),
                    copy: ("Would add to Todos.", "Added to Todos."),
                },
            )
            .await
            .map(|(copy, id, aspect)| moved(outcome(copy, None, id, aspect)))
        }
        ModeKindData::Archive => {
            let response = super::records::file(state, message_id, None, dry_run).await?;
            let record_id = match response {
                ResponseData::RecordChange { change } => {
                    if change.message.starts_with(super::records::ALREADY_FILED) {
                        return Ok(moved(outcome(
                            "Already in Records.".to_string(),
                            None,
                            None,
                            None,
                        )));
                    }
                    change.records.first().map(|record| record.id.clone())
                }
                _ => None,
            };
            aspect_move(
                state,
                AspectMove {
                    account_id: &account_id,
                    message_id,
                    dry_run,
                    aspect_id: record_id,
                    correction: correction("email"),
                    copy: ("Would file in Records.", "Filed in Records."),
                },
            )
            .await
            .map(|(copy, id, aspect)| moved(outcome(copy, None, id, aspect)))
        }
    }
}

fn moved(outcome: MoveOutcomeData) -> ResponseData {
    ResponseData::MessageMoved { outcome }
}

struct AspectMove<'a> {
    account_id: &'a AccountId,
    message_id: &'a MessageId,
    dry_run: bool,
    aspect_id: Option<String>,
    correction: NewCorrection,
    copy: (&'static str, &'static str),
}

async fn aspect_move(
    state: &AppState,
    request: AspectMove<'_>,
) -> Result<(String, Option<i64>, Option<String>), HandlerError> {
    if request.dry_run {
        return Ok((request.copy.0.to_string(), None, None));
    }
    state.store.ensure_arrival(request.message_id).await?;
    let id = state
        .store
        .insert_correction(&NewCorrection {
            aspect_id: request.aspect_id.clone(),
            ..request.correction
        })
        .await?;
    modes_changed(state, request.account_id);
    Ok((request.copy.1.to_string(), Some(id), request.aspect_id))
}

pub(super) async fn undo_move(state: &AppState, correction_id: i64) -> HandlerResult {
    let _sorting = state.rule_mutation_gate.lock().await;
    let correction = state
        .store
        .get_correction(correction_id)
        .await?
        .ok_or_else(|| HandlerError::InvalidRequest(format!("No correction {correction_id}.")))?;
    if correction.undone_at.is_none() {
        let fields = &correction.fields;
        let newer_stands = if fields.scope == "sender" {
            state
                .store
                .newer_sender_move_stands(&fields.account_id, &fields.sender_email, correction_id)
                .await?
        } else {
            let changes_mode = (fields.from_mode != fields.to_mode || fields.source != "not_sure")
                && matches!(
                    ModeKindData::parse(&fields.to_mode),
                    Some(ModeKindData::Messages | ModeKindData::Updates | ModeKindData::Reading)
                );
            match fields.message_id.as_ref() {
                Some(message_id) if changes_mode => {
                    state
                        .store
                        .newer_email_move_stands(message_id, correction_id)
                        .await?
                }
                _ => false,
            }
        };
        if newer_stands {
            return Err(HandlerError::InvalidRequest(
                "A newer move of this email stands. Undo that one first.".into(),
            ));
        }
    }
    if !state
        .store
        .mark_correction_undone(correction_id, Utc::now())
        .await?
    {
        return Ok(ResponseData::MoveUndone {
            correction_id,
            copy: "Already undone.".to_string(),
        });
    }
    revert(state, &correction).await?;
    modes_changed(state, &correction.fields.account_id);
    let back = ArrivalBucketData::parse(&correction.fields.from_mode).map_or_else(
        || "where it was".to_string(),
        |bucket| {
            bucket.mode().map_or_else(
                || bucket.label(1).trim_start_matches("1 ").to_string(),
                |mode| mode.name().to_string(),
            )
        },
    );
    Ok(ResponseData::MoveUndone {
        correction_id,
        copy: format!("Moved back to {back}."),
    })
}

async fn revert(state: &AppState, correction: &Correction) -> Result<(), HandlerError> {
    let fields = &correction.fields;
    if fields.scope == "sender" {
        let previous = fields
            .prior_disposition
            .as_deref()
            .and_then(ScreenerDisposition::from_db_str)
            .and_then(mail_kind::kind_for);
        super::places::apply_sender_kind(
            state,
            &fields.account_id,
            &fields.sender_email,
            previous,
            fields.prior_decided_at,
        )
        .await?;
        state.store.restore_superseded_moves(correction.id).await?;
        replace_sender(state, &fields.account_id, &fields.sender_email).await?;
        return Ok(());
    }
    let Some(message_id) = fields.message_id.as_ref() else {
        return Ok(());
    };
    match ModeKindData::parse(&fields.to_mode) {
        Some(ModeKindData::Todo) => {
            if let Some(todo) = &fields.aspect_id {
                state
                    .store
                    .set_todos_state(
                        std::slice::from_ref(todo),
                        &[mxr_store::TodoState::Open],
                        mxr_store::TodoState::Dismissed,
                        Utc::now(),
                    )
                    .await?;
            }
        }
        Some(ModeKindData::Archive) => {
            if let Some(record) = &fields.aspect_id {
                super::records::dismiss(state, std::slice::from_ref(record), false, false).await?;
            }
        }
        Some(_) if fields.from_mode != fields.to_mode || fields.source != "not_sure" => {
            state
                .store
                .set_arrival_move(
                    message_id,
                    fields.prior_moved_to.as_deref(),
                    fields.prior_moved_at,
                )
                .await?;
            if let Some(envelope) = state.store.get_envelope(message_id).await? {
                replace(
                    state,
                    &fields.account_id,
                    vec![(message_id.clone(), envelope.thread_id)],
                )
                .await?;
            }
        }
        _ => {}
    }
    Ok(())
}

pub(super) async fn set_sender_kind(
    state: &AppState,
    account_id: &AccountId,
    sender_email: &str,
    kind: Option<SenderKindData>,
) -> HandlerResult {
    let _sorting = state.rule_mutation_gate.lock().await;
    let sender_email = sender_email.trim().to_ascii_lowercase();
    if sender_email.is_empty() {
        return Err(HandlerError::from(
            "sender email cannot be empty".to_string(),
        ));
    }
    let applied =
        super::places::apply_sender_kind(state, account_id, &sender_email, kind, None).await?;
    let previous = applied.previous;
    if let Err(error) = after_sender_kind(state, account_id, &sender_email, applied, kind).await {
        tracing::warn!(%error, "arrivals: recording a sender's mode failed");
    }
    Ok(ResponseData::SenderKindSet {
        account_id: account_id.clone(),
        sender_email,
        sender_kind: kind,
        previous,
    })
}

async fn after_sender_kind(
    state: &AppState,
    account_id: &AccountId,
    sender_email: &str,
    applied: super::places::AppliedKind,
    kind: Option<SenderKindData>,
) -> Result<(), HandlerError> {
    let previous = applied.previous;
    let now = Utc::now();
    let latest = state
        .store
        .latest_sender_correction(account_id, sender_email)
        .await?;
    let undoes_latest =
        latest.as_ref().is_some_and(|latest| {
            (now - latest.fields.created_at).num_seconds() <= SENDER_UNDO_WINDOW_SECS
                && latest.fields.prior_disposition.as_deref().map(|prior| {
                    ScreenerDisposition::from_db_str(prior).and_then(mail_kind::kind_for)
                }) == Some(kind)
        });
    if undoes_latest {
        if let Some(latest) = latest {
            state.store.mark_correction_undone(latest.id, now).await?;
            state.store.restore_superseded_moves(latest.id).await?;
            if let (Some(_), Some(at)) = (kind, latest.fields.prior_decided_at) {
                state
                    .store
                    .set_screener_decided_at(account_id, sender_email, at)
                    .await?;
            }
        }
    } else if previous != kind {
        let name = |kind: Option<SenderKindData>| {
            kind.map_or("auto", |kind| bucket_for_kind(kind).id())
                .to_string()
        };
        let id = state
            .store
            .insert_correction(&NewCorrection {
                account_id: account_id.clone(),
                scope: "sender".to_string(),
                message_id: None,
                sender_email: sender_email.to_string(),
                from_mode: name(previous),
                to_mode: name(kind),
                rule: None,
                source: "sender".to_string(),
                created_at: now,
                prior_moved_to: None,
                prior_moved_at: None,
                prior_disposition: Some(
                    previous
                        .map(|kind| mail_kind::disposition_for(kind).as_db_str().to_string())
                        .unwrap_or_default(),
                ),
                prior_decided_at: applied.previous_decided_at,
                aspect_id: None,
                profile_json: None,
            })
            .await?;
        if kind.is_some() {
            state
                .store
                .supersede_sender_moves(account_id, sender_email, id)
                .await?;
        }
    }
    replace_sender(state, account_id, sender_email).await?;
    modes_changed(state, account_id);
    Ok(())
}

pub(super) async fn list_corrections(
    state: &AppState,
    account_id: Option<&AccountId>,
    limit: u32,
) -> HandlerResult {
    let accounts = scoped_accounts(state, account_id).await?;
    let corrections = state
        .store
        .list_corrections(&accounts, limit.clamp(1, 1000))
        .await?
        .into_iter()
        .map(|correction| CorrectionData {
            id: correction.id,
            account_id: correction.fields.account_id,
            scope: correction.fields.scope,
            message_id: correction.fields.message_id,
            sender_email: correction.fields.sender_email,
            from_mode: correction.fields.from_mode,
            to_mode: correction.fields.to_mode,
            rule: correction.fields.rule,
            source: correction.fields.source,
            created_at: correction.fields.created_at,
            undone_at: correction.undone_at,
        })
        .collect();
    Ok(ResponseData::Corrections { corrections })
}

async fn email_profile(
    state: &AppState,
    account_id: &AccountId,
    message_id: &MessageId,
    thread_id: &ThreadId,
) -> Option<String> {
    let messages = state
        .store
        .desk_messages_in_threads(account_id, std::slice::from_ref(thread_id))
        .await
        .ok()?;
    let target = messages.iter().find(|m| &m.id == message_id)?;
    let senders = super::sender_context::Senders::load_raw(state, account_id, &messages)
        .await
        .ok()?;
    let is_self = super::sender_context::self_matcher(state, account_id)
        .await
        .ok()?;
    let signals = senders.signals(target, &is_self);
    let profile = super::mail_kind::profile(&signals);
    serde_json::to_string(&profile).ok()
}
