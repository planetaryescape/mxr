use super::HandlerError;
use crate::state::AppState;
use chrono::{DateTime, Datelike, Duration, Local, NaiveDate, TimeZone, Utc};
use mxr_core::id::AccountId;
use mxr_protocol::{
    todo_copy, ClockTimeData, TodoActionData, TodoActionKindData, TodoAmountData, TodoData,
    TodoFieldData, TodoLooksDoneData, TodoNextData, TodoStateData, TodoWeekData,
};
use mxr_store::{TodoRecord, TodoState};
use mxr_todo::action_link::action_label;
use mxr_todo::money::format_amount;
use mxr_todo::provenance::FieldSources;
use mxr_todo::TodoKind;

pub(super) const COMING_UP_DAYS: i64 = 30;

pub(super) fn day_label<Tz: TimeZone>(at: DateTime<Utc>, tz: &Tz) -> String
where
    Tz::Offset: std::fmt::Display,
{
    at.with_timezone(tz).format("%a %-d %b").to_string()
}

fn time_label<Tz: TimeZone>(at: DateTime<Utc>, tz: &Tz) -> String
where
    Tz::Offset: std::fmt::Display,
{
    at.with_timezone(tz).format("%a %-d %b %H:%M").to_string()
}

pub(super) fn state_data(state: TodoState) -> TodoStateData {
    match state {
        TodoState::Open => TodoStateData::Open,
        TodoState::Done => TodoStateData::Done,
        TodoState::Dismissed => TodoStateData::Dismissed,
        TodoState::Expired => TodoStateData::Expired,
    }
}

pub(super) fn effective_surface(record: &TodoRecord) -> Option<DateTime<Utc>> {
    record.scheduled_for.or(record.surface_at)
}

pub(super) fn to_data(record: &TodoRecord, now: DateTime<Utc>) -> TodoData {
    to_data_in(record, now, &Local)
}

pub(super) fn to_data_in<Tz: TimeZone>(record: &TodoRecord, now: DateTime<Utc>, tz: &Tz) -> TodoData
where
    Tz::Offset: std::fmt::Display,
{
    let kind = TodoKind::parse(&record.kind).unwrap_or(TodoKind::Other);
    let fields = FieldSources::from_json(&record.field_sources);
    let overdue = record.due_at.is_some_and(|due| due < now);
    let when_label = when_label(record, kind, now, tz);
    let clock_times = ClockTimeData::list(
        record
            .due_at
            .filter(|due| when_label.ends_with(&time_label(*due, tz))),
        tz,
    );
    TodoData {
        id: record.id.clone(),
        account_id: record.account_id.clone(),
        kind: record.kind.clone(),
        verb: record.verb.clone(),
        title: record.title.clone(),
        counterparty: record.counterparty.clone(),
        person_label: fields
            .get("requester")
            .and_then(|p| p.evidence.clone())
            .or_else(|| {
                (kind == TodoKind::Promise)
                    .then(|| {
                        record
                            .counterparty
                            .as_ref()
                            .map(|person| format!("you promised {person}"))
                    })
                    .flatten()
            }),
        amount: record
            .amount_minor
            .zip(record.currency.as_ref())
            .map(|(minor, currency)| TodoAmountData {
                minor,
                currency: currency.clone(),
                display: if record.dedup_key.starts_with("record-renewal|")
                    && fields.get("amount").is_some_and(|field| !field.checked)
                {
                    format!("Estimated {}", format_amount(minor, currency))
                } else {
                    format_amount(minor, currency)
                },
            }),
        due_at: record.due_at,
        due_words: record.due_words.clone(),
        act_by_at: record.act_by_at,
        surface_at: record.surface_at,
        scheduled_for: record.scheduled_for,
        relevant_until: record.relevant_until,
        state: state_data(record.state),
        catchup: record.catchup.map(|catchup| catchup.as_str().to_string()),
        origin: record.origin.clone(),
        why: why_line(record),
        next: next_line(kind, record),
        when_label,
        clock_times,
        overdue,
        runway: runway(record, now),
        action: action(record, kind),
        looks_done: record
            .looks_done_reason
            .as_ref()
            .map(|reason| TodoLooksDoneData {
                message_id: record.looks_done_message_id.clone(),
                reason: reason.clone(),
            }),
        resolution: None,
        fields: fields
            .0
            .iter()
            .map(|(field, provenance)| TodoFieldData {
                field: field.clone(),
                source: provenance.source.as_str().to_string(),
                checked: provenance.checked,
                evidence: provenance.evidence.clone(),
                source_label: provenance.source.describe().to_string(),
            })
            .collect(),
        user_touched: record.user_touched(),
        thread_id: record.thread_id.clone(),
        source_message_id: record.source_message_id.clone(),
        source_date: record.source_date,
        source_filed_at: record.source_filed_at,
        source_subject: record.source_subject.clone(),
        unread: None,
        seen_revision: None,
        surfaced_at: record.surfaced_at,
        expired_at: record.expired_at,
        done_at: record.done_at,
        dismissed_at: record.dismissed_at,
        created_at: record.created_at,
        updated_at: record.updated_at,
    }
}

fn why_line(record: &TodoRecord) -> String {
    if record.has_stored_asks() && !record.reason.starts_with('"') {
        return record.reason.clone();
    }
    let reason = mxr_todo::detect::reason_without_layer(&record.reason);
    if record.has_stored_asks() {
        return reason.to_string();
    }
    format!("Here because: {}.", reason.trim().trim_end_matches('.'))
}

fn next_line(kind: TodoKind, record: &TodoRecord) -> Option<String> {
    if record.state != TodoState::Open {
        return None;
    }
    if record.dedup_key.starts_with("record-renewal|") {
        return Some("Review the plan, price and renewal date with the provider.".into());
    }
    match kind {
        TodoKind::Bill | TodoKind::PaymentFailed => {
            Some("When the receipt arrives, mxr quotes it here for you to confirm.".to_string())
        }
        TodoKind::Verify => Some("Lets go by itself once the link expires.".to_string()),
        TodoKind::Rsvp if record.origin == "ics" => {
            Some("Ticks itself off when mxr sees your answer to the invite.".to_string())
        }
        TodoKind::Renewal | TodoKind::Sign => Some(
            "When the confirmation arrives, mxr quotes it here for you to confirm.".to_string(),
        ),
        _ => None,
    }
}

fn when_label<Tz: TimeZone>(
    record: &TodoRecord,
    kind: TodoKind,
    now: DateTime<Utc>,
    tz: &Tz,
) -> String
where
    Tz::Offset: std::fmt::Display,
{
    if let Some(done) = record.done_at.filter(|_| record.state == TodoState::Done) {
        return format!("done {}", day_label(done, tz));
    }
    if record.dedup_key.starts_with("record-renewal|")
        && FieldSources::from_json(&record.field_sources)
            .get("due_at")
            .is_some_and(|field| !field.checked)
    {
        if let Some(due) = record.due_at {
            return format!("estimated renewal {}", day_label(due, tz));
        }
    }
    let due = record.due_at;
    let act_by = record.act_by_at;
    if let Some(surface) = effective_surface(record).filter(|surface| *surface > now) {
        let shows = format!("shows up {}", day_label(surface, tz));
        return match act_by.or(due) {
            Some(act_by) => format!("{shows} · act by {}", day_label(act_by, tz)),
            None => shows,
        };
    }
    let same_day = |a: DateTime<Utc>, b: DateTime<Utc>| {
        a.with_timezone(tz).date_naive() == b.with_timezone(tz).date_naive()
    };
    match (kind, act_by, due) {
        (TodoKind::Verify, _, Some(expiry)) => format!("link expires {}", time_label(expiry, tz)),
        (_, _, Some(due)) if due < now => format!("was due {}", day_label(due, tz)),
        (_, Some(act_by), Some(due)) if !same_day(act_by, due) => {
            format!(
                "act by {} · due {}",
                day_label(act_by, tz),
                day_label(due, tz)
            )
        }
        (_, _, Some(due)) => format!("act by {}", day_label(due, tz)),
        (_, Some(_), None) => "act now".to_string(),
        (_, None, None) => "no date".to_string(),
    }
}

fn runway(record: &TodoRecord, now: DateTime<Utc>) -> Option<f64> {
    let start = effective_surface(record)?;
    let end = record.due_at?;
    let span = (end - start).num_seconds();
    if span <= 0 {
        return Some(1.0);
    }
    #[expect(clippy::cast_precision_loss, reason = "a progress fraction")]
    let fill = (now - start).num_seconds() as f64 / span as f64;
    Some(fill.clamp(0.0, 1.0))
}

fn action(record: &TodoRecord, kind: TodoKind) -> Option<TodoActionData> {
    Some(TodoActionData {
        kind: TodoActionKindData::OpenEmail,
        label: action_label(kind),
        message_id: record.source_message_id.clone(),
        url: record.action_url.clone()?,
        domain: record.action_domain.clone(),
        trusted: false,
    })
}

pub(super) fn now_order(a: &TodoRecord, b: &TodoRecord, now: DateTime<Utc>) -> std::cmp::Ordering {
    let late = |record: &TodoRecord| record.due_at.is_some_and(|due| due < now);
    let deadline = |record: &TodoRecord| record.act_by_at.or(record.due_at);
    let promise_last = |record: &TodoRecord| u8::from(record.kind != "promise");
    late(b)
        .cmp(&late(a))
        .then_with(|| match (deadline(a), deadline(b)) {
            (Some(x), Some(y)) => x.date_naive().cmp(&y.date_naive()),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => std::cmp::Ordering::Equal,
        })
        .then_with(|| promise_last(a).cmp(&promise_last(b)))
        .then_with(|| deadline(a).cmp(&deadline(b)))
        .then_with(|| a.id.cmp(&b.id))
}

#[derive(Default)]
pub(super) struct Bands {
    pub now: Vec<TodoData>,
    pub coming_up: Vec<TodoWeekData>,
    pub later: Vec<TodoData>,
    pub whenever: Vec<TodoData>,
    pub done_this_week: Vec<TodoData>,
    pub next_surface: Option<TodoNextData>,
    pub next_says: Option<String>,
    pub first_now: Option<TodoRecord>,
}

pub(super) fn bands<Tz: TimeZone>(records: Vec<TodoRecord>, now: DateTime<Utc>, tz: &Tz) -> Bands
where
    Tz::Offset: std::fmt::Display,
{
    let week_start = start_of_week(now, tz);
    let horizon = now + Duration::days(COMING_UP_DAYS);
    let mut now_rows = Vec::new();
    let mut coming = Vec::new();
    let mut later = Vec::new();
    let mut whenever = Vec::new();
    let mut done = Vec::new();
    for record in records {
        match record.state {
            TodoState::Done => {
                if record.done_at.is_some_and(|at| at >= week_start) {
                    done.push(record);
                }
            }
            TodoState::Open if record.catchup == Some(mxr_store::TodoCatchup::Pending) => {}
            TodoState::Open => match effective_surface(&record) {
                None => whenever.push(record),
                Some(at) if at <= now => now_rows.push(record),
                Some(at) if at <= horizon => coming.push(record),
                Some(_) => later.push(record),
            },
            TodoState::Dismissed | TodoState::Expired => {}
        }
    }
    now_rows.sort_by(|a, b| now_order(a, b, now));
    coming.sort_by_key(|record| (effective_surface(record), record.id.clone()));
    later.sort_by_key(|record| (effective_surface(record), record.id.clone()));
    whenever.sort_by(|a, b| {
        b.source_date
            .cmp(&a.source_date)
            .then_with(|| a.id.cmp(&b.id))
    });
    done.sort_by_key(|record| std::cmp::Reverse(record.done_at));

    let next = coming.first().or_else(|| later.first());
    let next_says = next.and_then(|record| says_when(record, now, tz));
    let next_surface = next.and_then(|record| {
        let at = effective_surface(record)?;
        Some(TodoNextData {
            todo_id: record.id.clone(),
            title: record.title.clone(),
            at,
            label: day_label(at, tz),
        })
    });
    let mut weeks: Vec<TodoWeekData> = Vec::new();
    for record in &coming {
        let Some(at) = effective_surface(record) else {
            continue;
        };
        let monday = monday_of(at.with_timezone(tz).date_naive());
        let data = to_data_in(record, now, tz);
        match weeks.last_mut() {
            Some(week) if week.week_start == monday => week.todos.push(data),
            _ => weeks.push(TodoWeekData {
                week_start: monday,
                label: format!("wk of {}", monday.format("%-d %b")),
                todos: vec![data],
            }),
        }
    }
    Bands {
        first_now: now_rows.first().cloned(),
        now: now_rows
            .iter()
            .map(|record| to_data_in(record, now, tz))
            .collect(),
        coming_up: weeks,
        later: later
            .iter()
            .map(|record| to_data_in(record, now, tz))
            .collect(),
        whenever: whenever
            .iter()
            .map(|record| to_data_in(record, now, tz))
            .collect(),
        done_this_week: done
            .iter()
            .map(|record| to_data_in(record, now, tz))
            .collect(),
        next_surface,
        next_says,
    }
}

fn monday_of(day: NaiveDate) -> NaiveDate {
    day - Duration::days(i64::from(day.weekday().num_days_from_monday()))
}

pub(super) fn start_of_week<Tz: TimeZone>(now: DateTime<Utc>, tz: &Tz) -> DateTime<Utc> {
    let monday = monday_of(now.with_timezone(tz).date_naive());
    mxr_todo::timing::start_of_day(monday, tz, 0)
}

pub(super) fn headline<Tz: TimeZone>(
    count: usize,
    first: Option<&TodoRecord>,
    waiting: Waiting,
    now: DateTime<Utc>,
    tz: &Tz,
) -> String
where
    Tz::Offset: std::fmt::Display,
{
    let Some(first) = first else {
        return String::new();
    };
    let act_by = first
        .act_by_at
        .filter(|at| *at > now)
        .map(|at| at.with_timezone(tz).format(", act by %a").to_string())
        .unwrap_or_default();
    let lead = if count == 1 {
        format!("1 thing needs you. {}{act_by}.", first.title)
    } else {
        format!("{count} things need you. {} first{act_by}.", first.title)
    };
    match waiting.phrase() {
        Some(phrase) => format!("{lead} {phrase} might need you too."),
        None => lead,
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Waiting {
    pub older: usize,
    pub possible: usize,
    pub undated: usize,
}

impl Waiting {
    pub(super) async fn load(
        state: &AppState,
        account_id: Option<&AccountId>,
        undated: usize,
    ) -> Result<Self, HandlerError> {
        let (older, possible) = tokio::try_join!(
            state.store.count_catchup_todos(account_id),
            state.store.uncertain_asks(account_id),
        )?;
        Ok(Self {
            older: usize::try_from(older).unwrap_or(usize::MAX),
            possible: possible.len(),
            undated,
        })
    }

    fn phrase(self) -> Option<String> {
        let older = (self.older > 0).then(|| older_label(self.older));
        let possible = match self.possible {
            0 => None,
            1 => Some("1 email".to_string()),
            n => Some(format!("{n} emails")),
        };
        match (older, possible) {
            (Some(older), Some(possible)) => Some(format!("{older} and {possible}")),
            (older, possible) => older.or(possible),
        }
    }

    pub(super) fn line(self) -> Option<String> {
        let undated = match self.undated {
            0 => None,
            1 => Some("1 to-do has no date.".to_string()),
            n => Some(format!("{n} to-dos have no date.")),
        };
        let waiting = self
            .phrase()
            .map(|phrase| format!("{phrase} might need you."));
        let parts: Vec<String> = waiting.into_iter().chain(undated).collect();
        (!parts.is_empty()).then(|| format!("{} {}", todo_copy::NOTHING_DUE, parts.join(" ")))
    }
}

pub(super) fn older_label(count: usize) -> String {
    if count == 1 {
        "1 older to-do".to_string()
    } else {
        format!("{count} older to-dos")
    }
}

/// The next to-do in the words its own row uses: its due day, or the day a
/// snoozed one comes back.
fn says_when<Tz: TimeZone>(record: &TodoRecord, now: DateTime<Utc>, tz: &Tz) -> Option<String>
where
    Tz::Offset: std::fmt::Display,
{
    if let Some(due) = record.due_at {
        return Some(format!(
            "{} is due on {}.",
            record.title,
            day_label(due, tz)
        ));
    }
    let at = effective_surface(record)?;
    let day = |time: DateTime<Utc>| time.with_timezone(tz).date_naive();
    Some(if day(at) == day(now) {
        format!("{} comes back later today.", record.title)
    } else {
        format!("{} comes back on {}.", record.title, day_label(at, tz))
    })
}

pub(super) fn empty_state(never_had_any: bool, waiting: Waiting, next: Option<&str>) -> String {
    let line = waiting.line();
    if never_had_any && line.is_none() {
        return todo_copy::NEVER_HAD_ANY.to_string();
    }
    let lead = line.unwrap_or_else(|| todo_copy::CLEAR_FOR_NOW.to_string());
    match next {
        Some(next) => format!("{lead} {next}"),
        None => lead,
    }
}

pub(super) fn already_over_label(kind: &str, count: i64) -> String {
    let (one, many) = match kind {
        "bill" => ("old bill", "old bills"),
        "payment_failed" => ("old payment problem", "old payment problems"),
        "renewal" => ("past renewal", "past renewals"),
        "document" => ("past document renewal", "past document renewals"),
        "rsvp" => ("past invite", "past invites"),
        "verify" => ("expired link", "expired links"),
        "sign" => ("old signing request", "old signing requests"),
        "promise" => ("older promise", "older promises"),
        _ => ("past to-do", "past to-dos"),
    };
    if count == 1 {
        one.to_string()
    } else {
        many.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono_tz::Europe::London;
    use mxr_core::id::AccountId;

    fn at(m: u32, d: u32, h: u32) -> DateTime<Utc> {
        London
            .with_ymd_and_hms(2026, m, d, h, 0, 0)
            .single()
            .expect("valid time")
            .with_timezone(&Utc)
    }

    #[test]
    fn nothing_needs_you_is_said_only_when_no_group_is_waiting() {
        let waiting = |older, possible, undated| Waiting {
            older,
            possible,
            undated,
        };
        let said = |waiting| empty_state(false, waiting, None);
        assert_eq!(said(waiting(0, 0, 0)), "Nothing needs you.");
        assert_eq!(
            said(waiting(4, 9, 2)),
            "Nothing is due now. 4 older to-dos and 9 emails might need you. 2 to-dos have no date."
        );
        assert_eq!(
            said(waiting(1, 0, 0)),
            "Nothing is due now. 1 older to-do might need you."
        );
        assert_eq!(
            said(waiting(0, 0, 1)),
            "Nothing is due now. 1 to-do has no date."
        );
        assert_eq!(
            headline(
                1,
                Some(&record("a", "pay")),
                waiting(0, 1, 0),
                at(10, 5, 8),
                &London
            ),
            "1 thing needs you. Pay council tax, act by Wed. 1 email might need you too."
        );
    }

    fn record(id: &str, kind: &str) -> TodoRecord {
        TodoRecord {
            id: id.to_string(),
            account_id: AccountId::from_provider_id("fake", "me@example.com"),
            thread_id: None,
            source_message_id: None,
            source_date: Some(at(9, 28, 8)),
            source_filed_at: None,
            source_unread: None,
            source_subject: None,
            kind: kind.to_string(),
            verb: "pay".to_string(),
            doc_type: None,
            title: "Pay council tax".to_string(),
            counterparty: Some("Camden Council".to_string()),
            sender_domain: Some("camden.gov.uk".to_string()),
            amount_minor: Some(14200),
            currency: Some("GBP".to_string()),
            due_at: Some(at(10, 9, 23)),
            due_words: Some("payment due 9 October".to_string()),
            act_by_at: Some(at(10, 7, 23)),
            surface_at: Some(at(10, 4, 9)),
            scheduled_for: None,
            action_url: Some("https://www.camden.gov.uk/pay".to_string()),
            action_domain: Some("camden.gov.uk".to_string()),
            relevant_until: Some(at(10, 23, 23)),
            window_source: Some("rule".to_string()),
            state: TodoState::Open,
            expired_at: None,
            expired_at_birth: false,
            catchup: None,
            looks_done_message_id: None,
            looks_done_reason: None,
            origin: "rule".to_string(),
            reason: "\"payment due 9 October\" (rule)".to_string(),
            field_sources: r#"{"due_at":{"source":"rule","evidence":"payment due 9 October"}}"#
                .to_string(),
            user_edited: false,
            commitment_id: None,
            rules_version: 1,
            dedup_key: id.to_string(),
            surfaced_at: None,
            created_at: at(9, 28, 8),
            updated_at: at(9, 28, 8),
            done_at: None,
            dismissed_at: None,
        }
    }

    #[test]
    fn a_surfaced_bill_reads_as_an_instruction_with_its_dates_and_button() {
        let data = to_data_in(&record("a", "bill"), at(10, 5, 10), &London);
        assert_eq!(data.when_label, "act by Wed 7 Oct · due Fri 9 Oct");
        assert_eq!(
            data.amount.as_ref().map(|a| a.display.as_str()),
            Some("£142.00")
        );
        assert_eq!(data.why, "Here because: \"payment due 9 October\".");
        let action = data.action.expect("action");
        assert_eq!(action.label, "Open email to pay");
        assert_eq!(action.kind, TodoActionKindData::OpenEmail);
        assert!(!action.trusted);
        assert_eq!(data.fields[0].source_label, "a pattern in the email");
    }

    #[test]
    fn the_action_opens_the_email_and_names_the_links_domain() {
        let mut lookalike = record("b", "bill");
        lookalike.action_domain = Some("camden-gov.uk".to_string());
        lookalike.source_message_id = Some(mxr_core::id::MessageId::new());
        let action = to_data_in(&lookalike, at(10, 5, 10), &London)
            .action
            .expect("action");
        assert_eq!(action.label, "Open email to pay");
        assert_eq!(action.domain.as_deref(), Some("camden-gov.uk"));
        assert_eq!(action.message_id, lookalike.source_message_id);
    }

    #[test]
    fn overdue_todos_sort_before_in_time_now_rows_with_oldest_overdue_first() {
        let now = at(10, 15, 12);

        let mut act_now = record("a-act-now", "payment_failed");
        act_now.title = "Fix failed payment".to_string();
        act_now.due_at = None;
        act_now.act_by_at = Some(at(10, 14, 9));
        act_now.surface_at = Some(at(10, 14, 9));

        let mut older_overdue = record("b-older", "bill");
        older_overdue.title = "Pay October levy".to_string();
        older_overdue.due_at = Some(at(10, 1, 23));
        older_overdue.act_by_at = Some(at(10, 1, 23));
        older_overdue.surface_at = Some(at(9, 28, 9));

        let mut recent_overdue = record("c-recent", "bill");
        recent_overdue.title = "Pay recent invoice".to_string();
        recent_overdue.due_at = Some(at(10, 14, 23));
        recent_overdue.act_by_at = None;
        recent_overdue.surface_at = Some(at(10, 11, 9));

        let result = bands(vec![act_now, recent_overdue, older_overdue], now, &London);
        let ids: Vec<&str> = result.now.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, vec!["b-older", "c-recent", "a-act-now"]);
        assert!(result.now[0].overdue);
        assert!(result.now[1].overdue);
        assert!(!result.now[2].overdue);
        assert_eq!(
            result.first_now.as_ref().map(|t| t.id.as_str()),
            Some("b-older")
        );
    }
}
