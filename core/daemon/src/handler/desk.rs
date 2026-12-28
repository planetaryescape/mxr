use super::desk_lanes::{
    apply_pace, clean_subject, dedupe_by_precedence, sort_lane, thread_lanes, thread_starred,
    waiting_set_aside, AccountInputs, PaceDirection, WaitingAside, DESK_WINDOW_DAYS,
    DUE_AHEAD_DAYS,
};
use super::desk_timers::DeskTimers;
use super::messages_view::People;
pub(super) use super::sender_context::{attach_histories, self_matcher, Senders};
use super::turn_units::{TurnKeys, TurnUnits};
use super::HandlerResult;
use crate::state::AppState;
use chrono::{DateTime, Duration, Utc};
use futures::{StreamExt, TryStreamExt};
use mxr_core::id::{AccountId, MessageId, ThreadId};
use mxr_core::types::CalendarPartstat;
use mxr_protocol::{DeskElsewhereData, DeskLaneData, DeskLaneKind, DeskRowData, ResponseData};
use mxr_store::{
    CadenceDriftRow, CommitmentDirection, ContactCommitmentRecord, DeliveryListFilter,
    DeskLatestExchange, DeskMessage,
};
use std::collections::{HashMap, HashSet};

pub(super) async fn get_desk(
    state: &AppState,
    account_id: Option<&AccountId>,
    lane_limit: u32,
) -> HandlerResult {
    get_desk_at(state, account_id, lane_limit, Utc::now()).await
}

pub(super) async fn get_desk_at(
    state: &AppState,
    account_id: Option<&AccountId>,
    lane_limit: u32,
    now: DateTime<Utc>,
) -> HandlerResult {
    let started = std::time::Instant::now();
    let desk = compose_desk(state, account_id, now).await?;
    let lane = |kind| desk_lane(&desk.rows, kind, lane_limit);
    let people = desk.turn_units().split;
    let data = ResponseData::Desk {
        account_id: account_id.cloned(),
        owed: lane(DeskLaneKind::Owed),
        due: lane(DeskLaneKind::Due),
        waiting: lane(DeskLaneKind::Waiting),
        people_new: lane(DeskLaneKind::PeopleNew),
        people,
        elsewhere: desk.elsewhere,
        last_from_people_at: desk.last_from_people_at,
        generated_at: now,
    };
    tracing::debug!(
        accounts = desk.accounts,
        elapsed_ms = started.elapsed().as_secs_f64() * 1000.0,
        "desk composed"
    );
    Ok(data)
}

pub(super) struct ComposedDesk {
    pub rows: Vec<DeskRowData>,
    pub turn_keys: TurnKeys,
    pub screener_senders: Vec<(AccountId, String)>,
    pub lane_threads: HashSet<ThreadId>,
    pub elsewhere: DeskElsewhereData,
    last_from_people_at: Option<DateTime<Utc>>,
    accounts: usize,
}

impl ComposedDesk {
    pub(super) fn turn_units(&self) -> TurnUnits {
        let owed = desk_lane(&self.rows, DeskLaneKind::Owed, u32::MAX).rows;
        let new = desk_lane(&self.rows, DeskLaneKind::PeopleNew, u32::MAX).rows;
        let waiting = desk_lane(&self.rows, DeskLaneKind::Waiting, u32::MAX).rows;
        TurnUnits::from_lanes(&self.turn_keys, &owed, &new, &waiting)
    }
}

pub(super) async fn compose_desk(
    state: &AppState,
    account_id: Option<&AccountId>,
    now: DateTime<Utc>,
) -> Result<ComposedDesk, super::HandlerError> {
    let accounts: Vec<AccountId> = match account_id {
        Some(id) => vec![id.clone()],
        None => state
            .store
            .list_accounts()
            .await?
            .into_iter()
            .filter(|account| account.enabled)
            .map(|account| account.id)
            .collect(),
    };

    let mut rows = Vec::new();
    let mut turn_keys = TurnKeys::default();
    let mut screener_senders = Vec::new();
    let mut lane_threads = HashSet::new();
    let mut elsewhere = DeskElsewhereData::default();
    let mut last_from_people_at: Option<DateTime<Utc>> = None;
    let mut desks = futures::stream::iter(accounts.iter().cloned())
        .map(|account| async move {
            let desk = account_desk(state, &account, now).await?;
            Ok::<_, super::HandlerError>((account, desk))
        })
        .buffered(3);
    while let Some((account, desk)) = desks.try_next().await? {
        rows.extend(desk.rows);
        turn_keys.extend(desk.turn_keys);
        lane_threads.extend(desk.lane_threads);
        screener_senders.extend(
            desk.screener_senders
                .into_iter()
                .map(|email| (account.clone(), email)),
        );
        elsewhere.reading += desk.elsewhere.reading;
        elsewhere.paper_trail += desk.elsewhere.paper_trail;
        if desk.elsewhere.screener > 0 && elsewhere.screener_account.is_none() {
            elsewhere.screener = desk.elsewhere.screener;
            elsewhere.screener_account = Some(account.clone());
        }
        elsewhere.invites += desk.elsewhere.invites;
        last_from_people_at = last_from_people_at.max(desk.last_from_people_at);
    }
    elsewhere.deliveries = count_active_deliveries(state, &accounts).await?;
    Ok(ComposedDesk {
        rows: dedupe_by_precedence(rows),
        turn_keys,
        screener_senders,
        lane_threads,
        elsewhere,
        last_from_people_at,
        accounts: accounts.len(),
    })
}

pub(super) fn desk_lane(rows: &[DeskRowData], kind: DeskLaneKind, limit: u32) -> DeskLaneData {
    let mut lane_rows: Vec<DeskRowData> = rows
        .iter()
        .filter(|row| row.lane == kind)
        .cloned()
        .collect();
    sort_lane(kind, &mut lane_rows);
    let total = lane_rows.len() as u32;
    lane_rows.truncate(limit as usize);
    DeskLaneData {
        rows: lane_rows,
        total,
    }
}

pub(super) async fn thread_turn(
    state: &AppState,
    account_id: &AccountId,
    thread_id: &ThreadId,
    now: DateTime<Utc>,
) -> Result<Option<DeskRowData>, super::HandlerError> {
    let store = &state.store;
    let messages = store
        .desk_messages_in_threads(account_id, std::slice::from_ref(thread_id))
        .await?;
    let timers = DeskTimers::new(
        store.desk_reply_later(account_id).await?,
        store
            .desk_reminders(account_id, now - Duration::days(DESK_WINDOW_DAYS))
            .await?,
    );
    let senders = Senders::load_for_view(state, account_id, &messages).await?;
    let is_self = self_matcher(state, account_id).await?;
    let dismissed = super::mode_marks::messages_dismissals(state, account_id).await?;
    let lanes = thread_lanes(&AccountInputs {
        pending_threads: &senders.pending_threads(&messages, &is_self),
        assessments: &senders.assessments,
        asks: &senders.asks,
        account_id,
        messages: &messages,
        contacts: &senders.contacts,
        written_to: &senders.written_to,
        screener: &senders.screener,
        dismissed: &dismissed,
        timers: &timers,
        is_self: &is_self,
        moves: &senders.moves,
        treatments: &senders.treatments,
        shape: super::conversation_shape::shape_config(state),
        now,
    });
    let in_turn = lanes.rows.iter().any(|draft| {
        draft.row.thread_id == *thread_id && super::desk_lanes::needs_attention(&draft.row)
    });
    if !in_turn {
        return Ok(None);
    }
    let desk = compose_desk(state, Some(account_id), now).await?;
    Ok(desk
        .rows
        .into_iter()
        .find(|row| row.thread_id == *thread_id && super::desk_lanes::needs_attention(row)))
}

impl Senders {
    pub(super) async fn load(
        state: &AppState,
        account_id: &AccountId,
        messages: &[DeskMessage],
    ) -> Result<Self, super::HandlerError> {
        let mut senders = Self::load_context(state, account_id, messages, false).await?;
        let ids: Vec<_> = messages.iter().map(|m| m.id.clone()).collect();
        (senders.assessments, senders.asks) = state
            .store
            .assessment_facets_for_messages(account_id, &ids)
            .await?;
        let own = self_matcher(state, account_id).await?;
        let pending = senders.pending_threads(messages, &own);
        if super::assessments::sort_for_read(state, account_id, &pending).await? {
            (senders.assessments, senders.asks) = state
                .store
                .assessment_facets_for_messages(account_id, &ids)
                .await?;
        }
        for message in messages {
            if senders
                .assessments
                .get(&message.id)
                .is_some_and(|a| a.facts.written_to)
            {
                senders
                    .written_to
                    .insert(message.from.email.to_ascii_lowercase());
            }
        }
        Ok(senders)
    }

    pub(super) async fn load_for_view(
        state: &AppState,
        account_id: &AccountId,
        messages: &[DeskMessage],
    ) -> Result<Self, super::HandlerError> {
        let mut senders = Self::load(state, account_id, messages).await?;
        let own = self_matcher(state, account_id).await?;
        let pending = senders.pending_threads(messages, &own);
        if !pending.is_empty() {
            let fallback_ids: Vec<_> = messages
                .iter()
                .filter(|m| pending.contains(&m.thread_id))
                .filter(|m| {
                    !senders.asks.contains_key(&m.id)
                        || (!super::desk_lanes::is_outbound(m, &own)
                            && !senders.assessments.contains_key(&m.id))
                })
                .map(|m| m.id.clone())
                .collect();
            let (prior_homes, prior_asks) = state
                .store
                .prior_assessment_facets_for_messages(account_id, &fallback_ids)
                .await?;
            for (id, home) in prior_homes {
                senders.assessments.entry(id).or_insert(home);
            }
            for (id, ask) in prior_asks {
                senders.asks.entry(id).or_insert(ask);
            }
            for message in messages {
                if senders
                    .assessments
                    .get(&message.id)
                    .is_some_and(|a| a.facts.written_to)
                {
                    senders
                        .written_to
                        .insert(message.from.email.to_ascii_lowercase());
                }
            }
        }
        Ok(senders)
    }
}

struct AccountDesk {
    rows: Vec<DeskRowData>,
    turn_keys: TurnKeys,
    screener_senders: HashSet<String>,
    lane_threads: HashSet<ThreadId>,
    elsewhere: DeskElsewhereData,
    last_from_people_at: Option<DateTime<Utc>>,
}

async fn account_desk(
    state: &AppState,
    account_id: &AccountId,
    now: DateTime<Utc>,
) -> Result<AccountDesk, super::HandlerError> {
    let store = &state.store;
    let mut messages = store
        .desk_thread_messages(account_id, now - Duration::days(DESK_WINDOW_DAYS))
        .await?;
    let timers = DeskTimers::new(
        store.desk_reply_later(account_id).await?,
        store
            .desk_reminders(account_id, now - Duration::days(DESK_WINDOW_DAYS))
            .await?,
    );
    let loaded: HashSet<&ThreadId> = messages.iter().map(|m| &m.thread_id).collect();
    let mut back: Vec<ThreadId> = timers
        .maybe_back(now)
        .filter(|thread| !loaded.contains(thread))
        .cloned()
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    back.sort_by_key(ThreadId::as_str);
    messages.extend(store.desk_messages_in_threads(account_id, &back).await?);

    let senders = Senders::load_for_view(state, account_id, &messages).await?;
    let is_self = self_matcher(state, account_id).await?;
    let dismissed = super::mode_marks::messages_dismissals(state, account_id).await?;
    let mut lanes = thread_lanes(&AccountInputs {
        pending_threads: &senders.pending_threads(&messages, &is_self),
        assessments: &senders.assessments,
        asks: &senders.asks,
        account_id,
        messages: &messages,
        contacts: &senders.contacts,
        written_to: &senders.written_to,
        screener: &senders.screener,
        dismissed: &dismissed,
        timers: &timers,
        is_self: &is_self,
        moves: &senders.moves,
        treatments: &senders.treatments,
        shape: super::conversation_shape::shape_config(state),
        now,
    });

    let people = People::new(&store.person_links(account_id).await?);
    let mut turn_keys = TurnKeys::default();
    turn_keys.add_account(
        account_id,
        &people,
        &lanes.turn_people,
        lanes.rows.iter().map(|draft| &draft.row),
    );
    let screener_senders = std::mem::take(&mut lanes.screener_senders);
    let lane_threads = lanes
        .rows
        .iter()
        .map(|draft| draft.row.thread_id.clone())
        .collect();
    let mut rows: Vec<(DeskRowData, Option<PaceDirection>)> = lanes
        .rows
        .drain(..)
        .map(|draft| (draft.row, draft.pace))
        .collect();

    let due = due_commitments(state, account_id, now).await?;
    let already: HashSet<String> = rows
        .iter()
        .map(|(row, _)| row.counterparty_email.to_ascii_lowercase())
        .chain(
            due.iter()
                .map(|(commitment, _)| commitment.email.to_ascii_lowercase()),
        )
        .collect();
    let drifting: Vec<(CadenceDriftRow, DateTime<Utc>)> = store
        .list_cadence_drift(account_id)
        .await?
        .into_iter()
        .filter(|drift| !already.contains(&drift.email.to_ascii_lowercase()))
        .filter_map(|drift| drift.last_contact_at.map(|last| (drift, last)))
        .collect();
    let wanted: Vec<_> = drifting
        .iter()
        .map(|(drift, last)| (drift.email.clone(), *last))
        .collect();
    let exchanges = store.desk_latest_exchanges(account_id, &wanted).await?;

    let wanted_threads: HashSet<ThreadId> = due
        .iter()
        .map(|(commitment, _)| commitment.thread_id.clone())
        .chain(
            exchanges
                .values()
                .map(|exchange| exchange.thread_id.clone()),
        )
        .collect();
    let mut threads: Threads = HashMap::new();
    for thread in messages.chunk_by(|a, b| a.thread_id == b.thread_id) {
        if let Some(first) = thread.first() {
            if wanted_threads.contains(&first.thread_id) {
                threads.insert(first.thread_id.clone(), thread.to_vec());
            }
        }
    }
    let mut missing: Vec<ThreadId> = wanted_threads
        .into_iter()
        .filter(|thread| !threads.contains_key(thread))
        .collect();
    missing.sort_by_key(ThreadId::as_str);
    for message in store.desk_messages_in_threads(account_id, &missing).await? {
        threads
            .entry(message.thread_id.clone())
            .or_default()
            .push(message);
    }
    rows.extend(due_rows(account_id, due, &threads, now));
    let drift = drift_rows(
        account_id,
        drifting,
        exchanges,
        &threads,
        &WaitingAside {
            dismissed: &dismissed,
            timers: &timers,
            answers: &|m: &DeskMessage| senders.answers(m, &is_self),
            now,
        },
    );
    rows.extend(drift);

    let mut paced: Vec<String> = rows
        .iter()
        .filter(|(_, pace)| pace.is_some())
        .map(|(row, _)| row.counterparty_email.to_ascii_lowercase())
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    paced.sort_unstable();
    let mut latencies: HashMap<(String, &'static str), Vec<i64>> = HashMap::new();
    for latency in store.desk_reply_latencies(account_id, &paced).await? {
        let direction = if latency.direction == "i_replied" {
            "mine"
        } else {
            "theirs"
        };
        latencies
            .entry((latency.email, direction))
            .or_default()
            .push(latency.latency_seconds);
    }
    let rows = rows
        .into_iter()
        .map(|(mut row, pace)| {
            if let Some(pace) = pace {
                let key = (
                    row.counterparty_email.to_ascii_lowercase(),
                    match pace {
                        PaceDirection::Mine => "mine",
                        PaceDirection::Theirs => "theirs",
                    },
                );
                apply_pace(&mut row, latencies.get(&key).map(Vec::as_slice));
            }
            row
        })
        .collect();

    lanes.elsewhere.invites = count_pending_invites(state, account_id, now).await?;
    Ok(AccountDesk {
        rows,
        turn_keys,
        screener_senders,
        lane_threads,
        elsewhere: lanes.elsewhere,
        last_from_people_at: lanes.last_from_people_at,
    })
}

type Threads = HashMap<ThreadId, Vec<DeskMessage>>;

async fn due_commitments(
    state: &AppState,
    account_id: &AccountId,
    now: DateTime<Utc>,
) -> Result<Vec<(ContactCommitmentRecord, DateTime<Utc>)>, super::HandlerError> {
    let horizon = now + Duration::days(DUE_AHEAD_DAYS);
    let floor = now - Duration::days(DESK_WINDOW_DAYS);
    Ok(state
        .store
        .desk_due_commitments(account_id, floor, horizon)
        .await?
        .into_iter()
        .filter_map(|commitment| {
            let by_when = commitment.actionable_by_when()?;
            (commitment.direction == CommitmentDirection::Yours
                && by_when <= horizon
                && by_when >= floor)
                .then_some((commitment, by_when))
        })
        .collect())
}

fn due_rows(
    account_id: &AccountId,
    due: Vec<(ContactCommitmentRecord, DateTime<Utc>)>,
    threads: &Threads,
    now: DateTime<Utc>,
) -> Vec<(DeskRowData, Option<PaceDirection>)> {
    due.into_iter()
        .map(|(commitment, due)| {
            let thread = threads
                .get(&commitment.thread_id)
                .map(Vec::as_slice)
                .unwrap_or_default();
            let age_seconds = (now - due).num_seconds();
            let row = DeskRowData {
                lane: DeskLaneKind::Due,
                account_id: account_id.clone(),
                thread_id: commitment.thread_id.clone(),
                message_id: commitment.evidence_msg_id.clone(),
                message_ids: thread_message_ids(thread, &commitment.evidence_msg_id),
                counterparty_email: commitment.email.clone(),
                counterparty_name: None,
                subject: thread
                    .last()
                    .map(|latest| clean_subject(&latest.subject))
                    .unwrap_or_default(),
                reason: format!("\u{201c}{}\u{201d}", commitment.what.trim()),
                since: due,
                age_seconds,
                usual_seconds: None,
                usual_samples: 0,
                overdue: age_seconds > 0,
                unread: false,
                starred: thread_starred(thread),
                commitment_id: Some(commitment.id),
                back_at: None,
            };
            (row, None)
        })
        .collect()
}

fn thread_message_ids(thread: &[DeskMessage], fallback: &MessageId) -> Vec<MessageId> {
    if thread.is_empty() {
        vec![fallback.clone()]
    } else {
        thread.iter().map(|message| message.id.clone()).collect()
    }
}

fn drift_rows(
    account_id: &AccountId,
    drifting: Vec<(CadenceDriftRow, DateTime<Utc>)>,
    mut exchanges: HashMap<String, DeskLatestExchange>,
    threads: &Threads,
    aside: &WaitingAside<'_>,
) -> Vec<(DeskRowData, Option<PaceDirection>)> {
    let now = aside.now;
    let mut rows = Vec::new();
    for (drift, last_contact) in drifting {
        let Some(exchange) = exchanges.remove(&drift.email.to_ascii_lowercase()) else {
            continue;
        };
        let thread = threads
            .get(&exchange.thread_id)
            .map(Vec::as_slice)
            .unwrap_or_default();
        if waiting_set_aside(thread, aside) {
            continue;
        }
        let expected_seconds = (drift.expected_days * 86_400.0).round() as i64;
        rows.push((
            DeskRowData {
                lane: DeskLaneKind::Waiting,
                account_id: account_id.clone(),
                thread_id: exchange.thread_id,
                message_id: exchange.message_id.clone(),
                message_ids: thread_message_ids(thread, &exchange.message_id),
                counterparty_email: drift.email,
                counterparty_name: drift.display_name,
                subject: clean_subject(&exchange.subject),
                reason: format!(
                    "usually in touch every {}",
                    days_phrase(drift.expected_days)
                ),
                since: last_contact,
                age_seconds: (now - last_contact).num_seconds(),
                usual_seconds: Some(expected_seconds),
                usual_samples: 0,
                overdue: true,
                unread: false,
                starred: thread_starred(thread),
                commitment_id: None,
                back_at: None,
            },
            None,
        ));
    }
    rows
}

fn days_phrase(days: f64) -> String {
    let days = days.round().max(1.0) as i64;
    match days {
        1 => "day".to_string(),
        7 => "week".to_string(),
        14 => "two weeks".to_string(),
        d if d % 7 == 0 => format!("{} weeks", d / 7),
        d => format!("{d} days"),
    }
}

async fn count_active_deliveries(
    state: &AppState,
    accounts: &[AccountId],
) -> Result<u32, super::HandlerError> {
    let deliveries = state
        .store
        .list_deliveries(DeliveryListFilter::Active)
        .await?;
    Ok(deliveries
        .iter()
        .filter(|delivery| accounts.contains(&delivery.account_id))
        .count() as u32)
}

async fn count_pending_invites(
    state: &AppState,
    account_id: &AccountId,
    now: DateTime<Utc>,
) -> Result<u32, super::HandlerError> {
    let ResponseData::Invites { invites } =
        super::mailbox::list_invites(state, Some(account_id), 200).await?
    else {
        return Ok(0);
    };
    Ok(invites
        .iter()
        .filter(|invite| {
            let metadata = &invite.metadata;
            let method = metadata
                .method
                .as_deref()
                .unwrap_or("")
                .to_ascii_uppercase();
            let cancelled = method == "CANCEL"
                || metadata
                    .status
                    .as_deref()
                    .is_some_and(|status| status.eq_ignore_ascii_case("CANCELLED"));
            let upcoming = mxr_core::calendar_time::calendar_start_utc(metadata)
                .is_none_or(|start| start >= now);
            (method.is_empty() || method == "REQUEST")
                && !cancelled
                && upcoming
                && matches!(
                    metadata.viewer_partstat,
                    None | Some(CalendarPartstat::NeedsAction | CalendarPartstat::Delegated)
                )
        })
        .count() as u32)
}

pub(super) async fn dismiss_threads(
    state: &AppState,
    thread_ids: &[mxr_core::id::ThreadId],
    dry_run: bool,
) -> HandlerResult {
    let threads = state
        .store
        .dismiss_desk_threads(thread_ids, dry_run)
        .await?
        .into_iter()
        .map(|(account_id, thread_id)| mxr_protocol::DeskThreadRefData {
            account_id,
            thread_id,
        })
        .collect();
    Ok(ResponseData::DeskThreadsDismissed { threads, dry_run })
}

pub(super) async fn restore_threads(
    state: &AppState,
    thread_ids: &[mxr_core::id::ThreadId],
) -> HandlerResult {
    let restored = state.store.restore_desk_threads(thread_ids).await?
        + state.store.clear_mode_done(thread_ids, "messages").await?;
    Ok(ResponseData::DeskThreadsRestored { restored })
}
