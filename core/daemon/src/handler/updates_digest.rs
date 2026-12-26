use super::mode_rules::count_phrase;
use chrono::{DateTime, Duration, TimeZone, Utc};
use mxr_core::id::{AccountId, MessageId, ThreadId};
use mxr_deliveries::DeliveryStatus;
use mxr_protocol::{
    updates_copy, AutoTodoData, ClockTimeData, UpdateDeltaData, UpdateExpiredData, UpdateLineData,
    UpdateLinkData, UpdateNumberData, UpdateProvenanceData, UpdateSectionData, UpdateSignalData,
    UpdateSourceSettingData, UpdateTrackerData, UpdatesCutData, UpdatesDigestData,
    UpdatesSinceData,
};
use mxr_store::{Delivery, MessageImportance, PlaceMessage, TodoRecord, UpdateSourceRow};
use mxr_updates::{
    cuts::{day_time_label, digest_title, time_label},
    delta, signal, Cuts, Delta, Fact, FactSource, History, Quoted, Signal, TrackedOutcome,
};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, HashSet};

pub(super) const MUTE_SUGGEST_AFTER: i64 = 8;
const MUTE_SUGGEST_EVERY_DAYS: i64 = 30;
pub(super) const PARCEL_WRONG_DAYS: i64 = 7;
const PARCEL_DELIVERED_DAYS: i64 = 1;
const PARCEL_QUIET_PAST_ETA_DAYS: i64 = 7;
const PARCEL_QUIET_NO_ETA_DAYS: i64 = 14;

pub(super) struct Item {
    pub message: PlaceMessage,
    pub reason: String,
    pub fact: Fact,
}

#[derive(Debug, Clone, Default)]
pub(super) struct Scope {
    pub account_id: Option<AccountId>,
    pub cut: Option<DateTime<Utc>>,
    pub source_key: Option<String>,
    pub line_id: Option<String>,
    pub list_expired: bool,
}

struct Past {
    date: DateTime<Utc>,
    id: MessageId,
    template_key: String,
    numbers: Vec<Quoted>,
}

#[derive(Default)]
pub(super) struct Histories(HashMap<(AccountId, String), Vec<Past>>);

impl Histories {
    pub(super) fn add(&mut self, account: &AccountId, message: &PlaceMessage, fact: &Fact) {
        self.0
            .entry((account.clone(), fact.source_key.clone()))
            .or_default()
            .push(Past {
                date: message.date,
                id: message.id.clone(),
                template_key: fact.template_key.clone(),
                numbers: fact.numbers.clone(),
            });
    }

    pub(super) fn sort(&mut self) {
        for list in self.0.values_mut() {
            list.sort_by(|a, b| (a.date, a.id.as_uuid()).cmp(&(b.date, b.id.as_uuid())));
            list.dedup_by(|a, b| a.id == b.id);
        }
    }

    fn score<Tz: TimeZone>(&self, item: &Item, tz: &Tz) -> (Signal, Option<Delta>)
    where
        Tz::Offset: std::fmt::Display,
    {
        let key = (
            item.message.account_id.clone(),
            item.fact.source_key.clone(),
        );
        let list = self.0.get(&key).map_or(&[][..], Vec::as_slice);
        let at = (item.message.date, item.message.id.as_uuid());
        let earlier = &list[..list.partition_point(|past| (past.date, past.id.as_uuid()) < at)];
        let previous = earlier
            .iter()
            .rev()
            .find(|past| past.template_key == item.fact.template_key);
        let found = previous.and_then(|past| {
            delta(
                &item.fact.numbers,
                &past.numbers,
                item.message.date,
                past.date,
                tz,
            )
        });
        let history = History {
            source_seen: !earlier.is_empty(),
            template_seen: previous.is_some(),
            number_moved: found.as_ref().is_some_and(|d| d.change != 0.0),
        };
        (signal(item.fact.base_signal, history), found)
    }
}

pub(super) struct DigestInputs<'a, Tz: TimeZone> {
    pub filed: &'a HashMap<MessageId, DateTime<Utc>>,
    pub importance: &'a HashMap<MessageId, MessageImportance>,
    pub items: &'a [Item],
    pub histories: &'a Histories,
    pub sources: &'a HashMap<(AccountId, String), UpdateSourceRow>,
    pub todos: &'a [TodoRecord],
    pub deliveries: &'a [Delivery],
    pub delivery_sources: &'a HashMap<mxr_core::DeliveryId, HashSet<MessageId>>,
    pub alert_notes: &'a HashMap<MessageId, AutoTodoData>,
    pub parcel_notes: &'a HashMap<mxr_core::DeliveryId, AutoTodoData>,
    pub cuts: &'a Cuts,
    pub scope: &'a Scope,
    pub last_seen: Option<DateTime<Utc>>,
    pub never_had_any: bool,
    pub now: DateTime<Utc>,
    pub tz: &'a Tz,
}

struct Scored<'a> {
    item: &'a Item,
    signal: Signal,
    delta: Option<Delta>,
}

pub(super) struct Selection {
    pub thread_ids: Vec<ThreadId>,
    pub message_ids: Vec<MessageId>,
    pub token: String,
    pub shown_count: usize,
    pub source_count: usize,
    pub hidden: usize,
    pub in_todo: usize,
}

fn parcel_delivery_id(scope: &Scope) -> Option<&str> {
    scope.source_key.as_deref()?.strip_prefix("parcel:")
}

fn in_scope(
    item: &Item,
    scope: &Scope,
    deliveries: &[Delivery],
    delivery_sources: &HashMap<mxr_core::DeliveryId, HashSet<MessageId>>,
) -> bool {
    let Some(key) = scope.source_key.as_deref() else {
        return true;
    };
    if let Some(raw_id) = key.strip_prefix("parcel:") {
        return deliveries.iter().any(|delivery| {
            delivery.id.as_str() == raw_id
                && delivery.account_id == item.message.account_id
                && (delivery_sources
                    .get(&delivery.id)
                    .is_some_and(|ids| ids.contains(&item.message.id))
                    || delivery.thread_id.as_ref() == Some(&item.message.thread_id))
        });
    }
    item.fact.source_key == key
}

fn token(ids: &[&MessageId], cut_at: DateTime<Utc>) -> String {
    let mut sorted: Vec<String> = ids.iter().map(|id| id.as_str()).collect();
    sorted.sort_unstable();
    let mut hasher = Sha256::new();
    hasher.update(cut_at.timestamp().to_be_bytes());
    for id in sorted {
        hasher.update(id.as_bytes());
        hasher.update([0]);
    }
    hasher
        .finalize()
        .iter()
        .take(8)
        .map(|b| format!("{b:02x}"))
        .collect()
}

struct PageRows<'a> {
    shown: HashSet<&'a MessageId>,
    line: Option<HashSet<&'a MessageId>>,
}

fn select(
    items: &[Item],
    scope: &Scope,
    deliveries: &[Delivery],
    delivery_sources: &HashMap<mxr_core::DeliveryId, HashSet<MessageId>>,
    cut_at: DateTime<Utc>,
    PageRows { shown, line }: &PageRows<'_>,
    todo_threads: &HashSet<&ThreadId>,
) -> Selection {
    let parcel_scope = parcel_delivery_id(scope).is_some();
    let picked: Vec<&Item> = items
        .iter()
        .filter(|item| {
            (parcel_scope || item.message.date <= cut_at || shown.contains(&item.message.id))
                && in_scope(item, scope, deliveries, delivery_sources)
                && line
                    .as_ref()
                    .is_none_or(|line| line.contains(&item.message.id))
        })
        .collect();
    let ids: Vec<&MessageId> = picked.iter().map(|item| &item.message.id).collect();
    let mut seen = HashSet::new();
    let thread_ids: Vec<ThreadId> = picked
        .iter()
        .map(|item| &item.message.thread_id)
        .filter(|thread| seen.insert(*thread))
        .cloned()
        .collect();
    let on_page: Vec<&&Item> = picked
        .iter()
        .filter(|item| parcel_scope || shown.contains(&item.message.id))
        .collect();
    let sources: HashSet<(&AccountId, &str)> = on_page
        .iter()
        .map(|item| (&item.message.account_id, item.fact.source_key.as_str()))
        .collect();
    Selection {
        token: token(&ids, cut_at),
        shown_count: on_page.len(),
        hidden: ids.len() - on_page.len(),
        in_todo: thread_ids
            .iter()
            .filter(|t| todo_threads.contains(t))
            .count(),
        message_ids: ids.into_iter().cloned().collect(),
        source_count: sources.len(),
        thread_ids,
    }
}

fn plural(n: usize, one: &str, many: &str) -> String {
    count_phrase(super::display_count::count(n), one, many)
}

pub(super) struct LetGoText {
    pub line: String,
    pub detail: Option<String>,
}

pub(super) fn let_go_text(shown: u32, sources: u32, hidden: usize, in_todo: usize) -> LetGoText {
    let notices = |n: usize| plural(n, "notice", "notices");
    let mut exceptions = Vec::new();
    let line = if shown == 0 {
        format!(
            "Let go of {} that this page does not show.",
            notices(hidden)
        )
    } else {
        if hidden > 0 {
            exceptions.push(format!(
                "It also clears {hidden} that this page does not show."
            ));
        }
        let from = if sources == 0 {
            String::new()
        } else {
            format!(" from {}", count_phrase(sources, "source", "sources"))
        };
        format!(
            "Let go of {}{from}.",
            count_phrase(shown, "notice", "notices")
        )
    };
    match in_todo {
        0 => {}
        1 => exceptions.push("1 is in Todos too and stays there.".to_string()),
        n => exceptions.push(format!("{n} are in Todos too and stay there.")),
    }
    LetGoText {
        line,
        detail: (!exceptions.is_empty()).then(|| exceptions.join(" ")),
    }
}

fn hidden_line(hidden: usize, muted: usize, changes_only: usize, expired: usize) -> Option<String> {
    if hidden == 0 {
        return None;
    }
    let ended = hidden.saturating_sub(muted + changes_only + expired);
    let reasons: Vec<String> = [
        (muted, "from sources you muted"),
        (
            changes_only,
            "with no change, from sources you set to changes only",
        ),
        (expired, "out of date"),
        (ended, "about parcels that have ended"),
    ]
    .into_iter()
    .filter(|(count, _)| *count > 0)
    .map(|(count, reason)| {
        if count == hidden {
            reason.to_string()
        } else {
            format!("{count} {reason}")
        }
    })
    .collect();
    Some(format!(
        "{} hidden: {}. Letting go of the digest clears {} too.",
        plural(hidden, "more notice is", "more notices are"),
        reasons.join("; "),
        if hidden == 1 { "it" } else { "them" }
    ))
}

fn setting_of(
    sources: &HashMap<(AccountId, String), UpdateSourceRow>,
    account: &AccountId,
    key: &str,
) -> UpdateSourceSettingData {
    sources
        .get(&(account.clone(), key.to_string()))
        .and_then(|row| UpdateSourceSettingData::parse(&row.setting))
        .unwrap_or_default()
}

const fn signal_data(signal: Signal) -> UpdateSignalData {
    match signal {
        Signal::Routine => UpdateSignalData::Routine,
        Signal::Changed => UpdateSignalData::Changed,
        Signal::NewSource => UpdateSignalData::NewSource,
        Signal::Anomaly => UpdateSignalData::Anomaly,
        Signal::NeedsYou => UpdateSignalData::NeedsYou,
    }
}

fn numbers_data(numbers: &[Quoted]) -> Vec<UpdateNumberData> {
    numbers
        .iter()
        .map(|n| UpdateNumberData {
            raw: n.raw.clone(),
            value: n.value,
            unit: n.unit.clone(),
        })
        .collect()
}

fn delta_data(found: &Delta) -> UpdateDeltaData {
    UpdateDeltaData {
        raw: found.raw.clone(),
        previous_raw: found.previous_raw.clone(),
        change: found.change,
        text: found.text.clone(),
        against: found.against,
    }
}

fn provenance<Tz: TimeZone>(
    fact: &Fact,
    found: Option<&Delta>,
    tz: &Tz,
) -> Vec<UpdateProvenanceData>
where
    Tz::Offset: std::fmt::Display,
{
    let entry = |field: &str, source: &str, evidence: String| UpdateProvenanceData {
        field: field.to_string(),
        source: source.to_string(),
        evidence,
    };
    let mut out = vec![entry(
        "fact",
        "rule",
        match fact.fact_source {
            FactSource::Subject => "the subject, cleaned".to_string(),
            FactSource::Body => "the first line of the body; the subject says nothing".to_string(),
        },
    )];
    if !fact.numbers.is_empty() {
        let raws: Vec<&str> = fact.numbers.iter().map(|n| n.raw.as_str()).collect();
        out.push(entry(
            "numbers",
            "rule",
            format!("quoted from the email: {}", raws.join(", ")),
        ));
    }
    if let Some(found) = found {
        out.push(entry(
            "delta",
            "code",
            format!(
                "{} against {} on {}",
                found.raw,
                found.previous_raw,
                found.against.with_timezone(tz).format("%-d %b")
            ),
        ));
    }
    if let Some(window) = &fact.window {
        out.push(entry("window", &window.source, window.evidence.clone()));
    }
    if let Some(tracked) = &fact.tracked {
        out.push(entry(
            "state",
            "rule",
            format!("\"{}\" in the subject", tracked.state),
        ));
    }
    if fact.link.is_some() {
        out.push(entry(
            "link",
            "rule",
            "the first link named by the words around it".to_string(),
        ));
    }
    out
}

struct LineContext<'a, Tz: TimeZone> {
    inputs: &'a DigestInputs<'a, Tz>,
    digest_label: &'a str,
    digest_at: DateTime<Utc>,
    todo_by_thread: &'a HashMap<&'a ThreadId, &'a TodoRecord>,
}

fn source_line<Tz: TimeZone>(
    section: UpdateSectionData,
    id: String,
    members: &[&Scored<'_>],
    ctx: &LineContext<'_, Tz>,
) -> Option<UpdateLineData>
where
    Tz::Offset: std::fmt::Display,
{
    let newest = members
        .iter()
        .max_by_key(|m| (m.item.message.date, *m.item.message.id.as_uuid()))?;
    let strongest = members
        .iter()
        .map(|m| m.signal)
        .max()
        .unwrap_or(Signal::Routine);
    let lead = if section == UpdateSectionData::Changed && newest.item.fact.tracked.is_none() {
        members
            .iter()
            .filter(|m| m.signal == strongest || m.delta.is_some())
            .max_by_key(|m| {
                (
                    m.delta.as_ref().is_some_and(|d| d.change != 0.0),
                    m.item.message.date,
                )
            })
            .unwrap_or(newest)
    } else {
        newest
    };
    let fact = &lead.item.fact;
    let message = &newest.item.message;
    let mut message_ids = Vec::with_capacity(members.len());
    let mut thread_ids: Vec<ThreadId> = Vec::new();
    for member in members {
        message_ids.push(member.item.message.id.clone());
        if !thread_ids.contains(&member.item.message.thread_id) {
            thread_ids.push(member.item.message.thread_id.clone());
        }
    }
    let todo_record = thread_ids
        .iter()
        .find_map(|thread| ctx.todo_by_thread.get(thread));
    let todo = todo_record.map(|todo| todo.id.clone());
    let alert = members.iter().any(|m| m.item.fact.needs_you.is_some());
    let auto_todo = match todo_record.and_then(|record| super::alert_todos::created_note(record)) {
        Some(created) => Some(created),
        None if alert && todo.is_none() => members
            .iter()
            .filter_map(|m| ctx.inputs.alert_notes.get(&m.item.message.id))
            .next()
            .cloned(),
        None => None,
    };
    let todo_suggestion = if todo.is_some() {
        None
    } else {
        members
            .iter()
            .find_map(|m| m.item.fact.needs_you)
            .map(|needs| {
                let mut text = format!(
                    "Suggested to-do: {} from {}. t adds it.",
                    needs.label(),
                    mxr_updates::fact::branded_name(&fact.source_name, &fact.sender_host)
                );
                if let Some(note) = &auto_todo {
                    text.push(' ');
                    text.push_str(&note.reason_text);
                }
                text
            })
    };
    let first_at = members
        .iter()
        .map(|m| m.item.message.date)
        .min()
        .unwrap_or(message.date);
    let tracker = fact.tracked.as_ref().map(|tracked| UpdateTrackerData {
        kind: tracked.kind.as_str().to_string(),
        state: tracked.state.clone(),
        state_label: tracked.state.clone(),
        outcome: tracked.outcome.as_str().to_string(),
        steps: Vec::new(),
        step: None,
        detail: Some(match tracked.outcome {
            TrackedOutcome::Bad => format!(
                "{} since {}",
                plural(members.len(), "email", "emails"),
                time_label(first_at, ctx.inputs.tz)
            ),
            _ => plural(members.len(), "email", "emails"),
        }),
        delivery_id: None,
        items: Vec::new(),
        tracking_number: None,
        order_number: None,
    });
    let account = &message.account_id;
    let setting = setting_of(ctx.inputs.sources, account, &fact.source_key);
    let breakthrough_why = members
        .iter()
        .filter_map(|m| ctx.inputs.importance.get(&m.item.message.id))
        .find(|imp| imp.breakthrough && imp.dismissed_at.is_none())
        .map(|imp| format!("Important: {}.", imp.reason));
    let why = breakthrough_why.unwrap_or_else(|| {
        format!(
            "Here because: {}. In the {} digest.",
            newest.item.reason, ctx.digest_label
        )
    });
    Some(UpdateLineData {
        id,
        section,
        account_id: account.clone(),
        source_key: fact.source_key.clone(),
        source_name: if section == UpdateSectionData::NeedsALook {
            mxr_updates::fact::branded_name(&fact.source_name, &fact.sender_host)
        } else {
            fact.source_name.clone()
        },
        sender_email: message.from_email.to_ascii_lowercase(),
        fact: fact.text.clone(),
        fact_source: fact.fact_source.as_str().to_string(),
        code: members
            .iter()
            .filter(|member| {
                member.item.fact.code.is_some()
                    && member
                        .item
                        .fact
                        .code_expires
                        .is_some_and(|until| until > ctx.inputs.now)
            })
            .max_by_key(|member| member.item.message.date)
            .and_then(|member| member.item.fact.code.clone()),
        numbers: numbers_data(&fact.numbers),
        delta: lead.delta.as_ref().map(delta_data),
        signal: signal_data(strongest),
        count: super::display_count::count(members.len()),
        latest_message_id: Some(message.id.clone()),
        latest_message_pinned: message.pinned,
        unread: None,
        seen_revision: None,
        source_filed_at: ctx.inputs.filed.get(&message.id).copied(),
        fact_message_id: Some(lead.item.message.id.clone()),
        latest_thread_id: Some(message.thread_id.clone()),
        latest_at: message.date,
        clock_times: ClockTimeData::list(
            [ctx.digest_at, message.date]
                .into_iter()
                .chain(tracker.is_some().then_some(first_at)),
            ctx.inputs.tz,
        ),
        time_label: (section == UpdateSectionData::NeedsALook)
            .then(|| time_label(message.date, ctx.inputs.tz)),
        link: fact.link.as_deref().and_then(link_data),
        tracker,
        in_todo: todo.as_ref().map(|_| updates_copy::IN_TODO.to_string()),
        todo_id: todo,
        todo_suggestion,
        auto_todo,
        todo_title: fact.todo_title.clone(),
        why,
        setting,
        suggestion: None,
        provenance: provenance(fact, lead.delta.as_ref(), ctx.inputs.tz),
        message_ids,
        thread_ids,
    })
}

fn lines_for_source<Tz: TimeZone>(
    members: &[Scored<'_>],
    ctx: &LineContext<'_, Tz>,
) -> Vec<UpdateLineData>
where
    Tz::Offset: std::fmt::Display,
{
    let mut out = Vec::new();
    let Some(first) = members.first() else {
        return out;
    };
    let source = format!(
        "{}|{}",
        first.item.message.account_id, first.item.fact.source_key
    );
    let mut tracked: BTreeMap<&str, Vec<&Scored<'_>>> = BTreeMap::new();
    let mut needs: BTreeMap<&str, Vec<&Scored<'_>>> = BTreeMap::new();
    let mut rest: Vec<&Scored<'_>> = Vec::new();
    for member in members {
        if let Some(t) = &member.item.fact.tracked {
            tracked.entry(t.key.as_str()).or_default().push(member);
        } else if member.signal.needs_a_look() {
            needs
                .entry(member.item.fact.template_key.as_str())
                .or_default()
                .push(member);
        } else {
            rest.push(member);
        }
    }
    for (key, group) in tracked {
        let Some(latest) = group.iter().max_by_key(|m| m.item.message.date) else {
            continue;
        };
        let outcome = latest.item.fact.tracked.as_ref().map(|t| t.outcome);
        let moved = group
            .iter()
            .any(|m| m.item.fact.tracked.as_ref().map(|t| t.outcome) != outcome)
            || group.iter().any(|m| m.signal.is_change());
        let has_breakthrough = group.iter().any(|m| {
            ctx.inputs
                .importance
                .get(&m.item.message.id)
                .is_some_and(|imp| imp.breakthrough && imp.dismissed_at.is_none())
        });
        let section = match outcome {
            _ if has_breakthrough => UpdateSectionData::NeedsALook,
            Some(TrackedOutcome::Bad) => UpdateSectionData::NeedsALook,
            _ if moved => UpdateSectionData::Changed,
            _ => {
                rest.extend(group.iter().copied());
                continue;
            }
        };
        out.extend(source_line(
            section,
            format!("{source}|track|{key}"),
            &group,
            ctx,
        ));
    }
    for (template, group) in fold_repeats(needs) {
        out.extend(source_line(
            UpdateSectionData::NeedsALook,
            format!("{source}|needs|{template}"),
            &group,
            ctx,
        ));
    }
    if !rest.is_empty() {
        let changed = rest.iter().any(|m| m.signal.is_change());
        let section = if changed {
            UpdateSectionData::Changed
        } else {
            UpdateSectionData::Routine
        };
        out.extend(source_line(section, format!("{source}|source"), &rest, ctx));
    }
    out
}

fn fold_repeats<'a>(
    needs: BTreeMap<&'a str, Vec<&'a Scored<'a>>>,
) -> Vec<(&'a str, Vec<&'a Scored<'a>>)> {
    let mut by_kind: BTreeMap<&'static str, (&'a str, Vec<&'a Scored<'a>>)> = BTreeMap::new();
    let mut lines: Vec<(&'a str, Vec<&'a Scored<'a>>)> = Vec::new();
    for (template, group) in needs {
        let kind = group
            .iter()
            .filter_map(|m| Some((m.item.message.date, m.item.fact.needs_you?)))
            .max_by_key(|(date, _)| *date)
            .map(|(_, kind)| kind.as_str());
        match kind {
            Some(kind) => by_kind
                .entry(kind)
                .or_insert_with(|| (template, Vec::new()))
                .1
                .extend(group),
            None => lines.push((template, group)),
        }
    }
    lines.extend(by_kind.into_values());
    lines.sort_by_key(|(template, _)| *template);
    lines
}

fn by_source(scored: Vec<Scored<'_>>) -> BTreeMap<(String, String), Vec<Scored<'_>>> {
    let mut groups: BTreeMap<(String, String), Vec<Scored<'_>>> = BTreeMap::new();
    for entry in scored {
        groups
            .entry((
                entry.item.message.account_id.to_string(),
                entry.item.fact.source_key.clone(),
            ))
            .or_default()
            .push(entry);
    }
    groups
}

fn build_lines<'a, Tz: TimeZone>(
    scored: Vec<Scored<'a>>,
    ctx: &LineContext<'_, Tz>,
    cut_at: DateTime<Utc>,
) -> (Vec<UpdateLineData>, usize, usize)
where
    Tz::Offset: std::fmt::Display,
{
    let by_source = by_source(scored);
    let (mut lines, mut muted, mut changes_only) = (Vec::new(), 0, 0);
    for members in by_source.values() {
        let first = &members[0].item;
        match setting_of(
            ctx.inputs.sources,
            &first.message.account_id,
            &first.fact.source_key,
        ) {
            UpdateSourceSettingData::Muted => {
                muted += members
                    .iter()
                    .filter(|member| member.item.message.date <= cut_at)
                    .count();
                continue;
            }
            UpdateSourceSettingData::ChangesOnly => {
                for line in lines_for_source(members, ctx) {
                    if line.section == UpdateSectionData::Routine {
                        changes_only += line.message_ids.len();
                    } else {
                        lines.push(line);
                    }
                }
            }
            UpdateSourceSettingData::Breakthrough => {
                for mut line in lines_for_source(members, ctx) {
                    line.section = UpdateSectionData::NeedsALook;
                    if line.todo_id.is_none() && line.todo_suggestion.is_none() {
                        line.todo_suggestion = Some(format!(
                            "Suggested to-do: you asked to see every {} message first. t adds it.",
                            line.source_name
                        ));
                    }
                    lines.push(line);
                }
            }
            _ => lines.extend(lines_for_source(members, ctx)),
        }
    }
    (lines, muted, changes_only)
}

fn since_lines<Tz: TimeZone>(
    scored: Vec<Scored<'_>>,
    ctx: &LineContext<'_, Tz>,
) -> Vec<UpdateLineData>
where
    Tz::Offset: std::fmt::Display,
{
    let by_source = by_source(scored);
    by_source
        .into_iter()
        .filter(|(_, members)| {
            let first = &members[0].item;
            setting_of(
                ctx.inputs.sources,
                &first.message.account_id,
                &first.fact.source_key,
            ) != UpdateSourceSettingData::Muted
        })
        .filter_map(|((account, key), members)| {
            let strongest = members.iter().map(|m| m.signal).max()?;
            let section = if strongest.needs_a_look() {
                UpdateSectionData::NeedsALook
            } else if strongest.is_change() {
                UpdateSectionData::Changed
            } else {
                UpdateSectionData::Routine
            };
            let refs: Vec<&Scored<'_>> = members.iter().collect();
            source_line(section, format!("{account}|{key}|since"), &refs, ctx)
        })
        .collect()
}

pub(super) fn parcel_dedup_key(delivery: &Delivery) -> String {
    format!("update|delivery|{}|{}", delivery.id, delivery.status)
}

pub(super) fn parcel_todo_title(name: &str) -> String {
    format!("Check delivery from {name}")
}

fn link_data(url: &str) -> Option<UpdateLinkData> {
    Some(UpdateLinkData {
        domain: mxr_updates::text::link_domain(url)?,
        url: url.to_string(),
    })
}

pub(super) fn parcel_went_wrong(status: DeliveryStatus) -> bool {
    matches!(
        status,
        DeliveryStatus::Exception | DeliveryStatus::AttemptFail | DeliveryStatus::Returned
    )
}

pub(super) fn parcel_name(delivery: &Delivery) -> String {
    delivery
        .merchant
        .clone()
        .or_else(|| delivery.carrier.clone())
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| "Your parcel".to_string())
}

pub(super) fn parcel_quiet_since(delivery: &Delivery) -> Option<DateTime<Utc>> {
    if delivery.delivered_at.is_some() {
        return None;
    }
    if DeliveryStatus::parse(&delivery.status) == Some(DeliveryStatus::Cancelled) {
        return Some(delivery.last_event_at + Duration::days(PARCEL_DELIVERED_DAYS));
    }
    Some(delivery.eta_until.map_or_else(
        || delivery.last_event_at + Duration::days(PARCEL_QUIET_NO_ETA_DAYS),
        |eta| eta.max(delivery.last_event_at) + Duration::days(PARCEL_QUIET_PAST_ETA_DAYS),
    ))
}

const PARCEL_STEPS: [&str; 4] = ["ordered", "shipped", "out for delivery", "delivered"];

fn parcel_step(status: DeliveryStatus) -> Option<u32> {
    Some(match status {
        DeliveryStatus::Ordered | DeliveryStatus::InfoReceived => 0,
        DeliveryStatus::InTransit => 1,
        DeliveryStatus::OutForDelivery => 2,
        DeliveryStatus::Delivered => 3,
        _ => return None,
    })
}

fn parcel_label(status: DeliveryStatus) -> &'static str {
    match status {
        DeliveryStatus::Ordered => "ordered",
        DeliveryStatus::InfoReceived => "label created",
        DeliveryStatus::InTransit => "on its way",
        DeliveryStatus::OutForDelivery => "out for delivery",
        DeliveryStatus::AttemptFail => "delivery attempt failed",
        DeliveryStatus::AvailableForPickup => "ready to collect",
        DeliveryStatus::Delivered => "delivered",
        DeliveryStatus::Exception => "delivery problem",
        DeliveryStatus::Returned => "returned to sender",
        DeliveryStatus::Expired => "tracking expired",
        DeliveryStatus::Cancelled => "cancelled",
    }
}

pub(super) fn parcel_line<Tz: TimeZone>(
    delivery: &Delivery,
    previous_cut: DateTime<Utc>,
    todos: &[TodoRecord],
    now: DateTime<Utc>,
    tz: &Tz,
) -> Option<UpdateLineData>
where
    Tz::Offset: std::fmt::Display,
{
    let status = DeliveryStatus::parse(&delivery.status)?;
    let delivered_at = delivery
        .delivered_at
        .or_else(|| (status == DeliveryStatus::Delivered).then_some(delivery.last_event_at));
    let quiet_since = parcel_quiet_since(delivery);
    let (section, outcome, label) = if parcel_went_wrong(status) {
        if delivery.last_event_at < now - Duration::days(PARCEL_WRONG_DAYS) {
            return None;
        }
        (UpdateSectionData::NeedsALook, "bad", parcel_label(status))
    } else if let Some(at) = delivered_at {
        if at < now - Duration::days(PARCEL_DELIVERED_DAYS) {
            return None;
        }
        (UpdateSectionData::Changed, "good", "delivered")
    } else if status == DeliveryStatus::Expired {
        return None;
    } else if status == DeliveryStatus::Cancelled {
        if quiet_since.is_some_and(|quiet| quiet <= now) {
            return None;
        }
        (
            UpdateSectionData::Changed,
            "cancelled",
            parcel_label(status),
        )
    } else if let Some(quiet) = quiet_since.filter(|quiet| *quiet <= now) {
        if quiet <= previous_cut {
            return None;
        }
        (UpdateSectionData::Changed, "quiet", "went quiet")
    } else if delivery.last_event_at > previous_cut {
        (UpdateSectionData::Changed, "progress", parcel_label(status))
    } else {
        (UpdateSectionData::Routine, "progress", parcel_label(status))
    };
    let name = parcel_name(delivery);
    let mut detail = Vec::new();
    match outcome {
        "quiet" => detail.push("No recent update recorded in mxr".to_string()),
        "progress" => {
            if let Some(eta) = delivery.eta_until {
                detail.push(format!(
                    "Expected by {}",
                    eta.with_timezone(tz).format("%a %-d %b")
                ));
            } else if let Some(eta) = delivery.eta_from {
                detail.push(format!(
                    "Expected from {}",
                    eta.with_timezone(tz).format("%a %-d %b")
                ));
            }
        }
        _ => {}
    }
    if let Some(carrier) = delivery.carrier.as_ref().filter(|c| {
        !name.trim().eq_ignore_ascii_case(c.trim())
            && delivery
                .merchant
                .as_ref()
                .is_none_or(|merchant| !merchant.to_lowercase().starts_with(&c.to_lowercase()))
    }) {
        detail.push(carrier.clone());
    }
    let dedup = parcel_dedup_key(delivery);
    let todo = todos
        .iter()
        .find(|todo| {
            todo.dedup_key == dedup
                || (delivery.thread_id.is_some() && todo.thread_id == delivery.thread_id)
        })
        .map(|todo| todo.id.clone());
    let fact = match outcome {
        "quiet" => format!("Parcel from {name} went quiet"),
        _ => format!("Parcel {label}"),
    };
    Some(UpdateLineData {
        id: format!("parcel|{}", delivery.id),
        section,
        account_id: delivery.account_id.clone(),
        source_key: format!("parcel:{}", delivery.id),
        source_name: name.clone(),
        sender_email: String::new(),
        fact,
        fact_source: "rule".to_string(),
        code: None,
        numbers: Vec::new(),
        delta: None,
        signal: if section == UpdateSectionData::NeedsALook {
            UpdateSignalData::NeedsYou
        } else {
            UpdateSignalData::Changed
        },
        count: 1,
        message_ids: Vec::new(),
        thread_ids: delivery.thread_id.iter().cloned().collect(),
        latest_message_id: None,
        latest_message_pinned: false,
        unread: None,
        seen_revision: None,
        source_filed_at: None,
        fact_message_id: None,
        latest_thread_id: delivery.thread_id.clone(),
        latest_at: delivery.last_event_at,
        time_label: None,
        clock_times: Vec::new(),
        link: delivery.tracking_url.as_deref().and_then(link_data),
        tracker: Some(UpdateTrackerData {
            kind: "parcel".to_string(),
            state: delivery.status.clone(),
            state_label: label.to_string(),
            outcome: outcome.to_string(),
            steps: PARCEL_STEPS.iter().map(|s| (*s).to_string()).collect(),
            step: parcel_step(status),
            detail: (!detail.is_empty()).then(|| detail.join(" · ")),
            delivery_id: Some(delivery.id.to_string()),
            items: delivery
                .items
                .iter()
                .map(|item| mxr_protocol::DeliveryItemData {
                    name: item.name.clone(),
                    quantity: item.quantity,
                })
                .collect(),
            tracking_number: delivery.tracking_number.clone(),
            order_number: delivery.order_number.clone(),
        }),
        in_todo: todo.as_ref().map(|_| updates_copy::IN_TODO.to_string()),
        todo_id: todo,
        todo_suggestion: None,
        auto_todo: None,
        todo_title: parcel_todo_title(&name),
        why: "Here because: a parcel that mxr tracks. It leaves Notices when the delivery is over."
            .to_string(),
        setting: UpdateSourceSettingData::EveryDigest,
        suggestion: None,
        provenance: vec![UpdateProvenanceData {
            field: "state".to_string(),
            source: delivery.source.clone(),
            evidence: format!("delivery status {}", delivery.status),
        }],
    })
}

fn sort_lines(lines: &mut [UpdateLineData], section: UpdateSectionData) {
    if section == UpdateSectionData::Routine {
        lines.sort_by(|a, b| {
            b.count.cmp(&a.count).then_with(|| {
                a.source_name
                    .to_lowercase()
                    .cmp(&b.source_name.to_lowercase())
            })
        });
    } else {
        lines.sort_by(|a, b| {
            b.todo_suggestion
                .is_some()
                .cmp(&a.todo_suggestion.is_some())
                .then_with(|| b.latest_at.cmp(&a.latest_at))
                .then_with(|| a.id.cmp(&b.id))
        });
    }
}

fn headline(needs: usize, changed: usize, messages: u32, sources: u32) -> String {
    let notices = |kind: &str| {
        format!(
            "{} from {}",
            count_phrase(
                messages,
                &format!("{kind}notice"),
                &format!("{kind}notices")
            ),
            count_phrase(sources, "source", "sources")
        )
    };
    let lines = match (needs, changed) {
        (0, 0) if messages == 0 => return String::new(),
        (0, 0) => return format!("{}.", notices("routine ")),
        (0, changed) => format!("{} changed", plural(changed, "thing", "things")),
        (needs, changed) => {
            let look = plural(needs, "thing needs a look", "things need a look");
            if changed > 0 {
                format!("{look}, {changed} changed")
            } else {
                look
            }
        }
    };
    if messages == 0 {
        return format!("{lines}.");
    }
    format!("{lines}. {} in all.", notices(""))
}

fn mute_suggestion(
    line: &UpdateLineData,
    sources: &HashMap<(AccountId, String), UpdateSourceRow>,
    now: DateTime<Utc>,
) -> Option<String> {
    let row = sources.get(&(line.account_id.clone(), line.source_key.clone()))?;
    let asked_lately = row
        .suggested_at
        .is_some_and(|at| at > now - Duration::days(MUTE_SUGGEST_EVERY_DAYS));
    (line.setting == UpdateSourceSettingData::EveryDigest
        && row.let_go_streak >= MUTE_SUGGEST_AFTER
        && !asked_lately)
        .then(|| {
            format!(
                "You've let go of {} {} digests in a row without opening it. Mute it, or changes only?",
                line.source_name, row.let_go_streak
            )
        })
}

pub(super) fn compose<Tz: TimeZone>(inputs: &DigestInputs<'_, Tz>) -> (UpdatesDigestData, Selection)
where
    Tz::Offset: std::fmt::Display,
{
    let now = inputs.now;
    let tz = inputs.tz;
    let reference = inputs.scope.cut.map_or(now, |cut| cut.min(now));
    let window = inputs.cuts.window(reference, tz);
    let cut_label = time_label(window.at, tz);
    let next_time = time_label(window.next, tz);
    let next_label = day_time_label(window.next, now, tz);
    let todo_by_thread: HashMap<&ThreadId, &TodoRecord> = inputs
        .todos
        .iter()
        .filter_map(|todo| todo.thread_id.as_ref().map(|thread| (thread, todo)))
        .collect();

    let mut digest_scored = Vec::new();
    let mut since_scored = Vec::new();
    let mut expired = Vec::new();
    for item in inputs.items.iter().filter(|item| {
        in_scope(
            item,
            inputs.scope,
            inputs.deliveries,
            inputs.delivery_sources,
        )
    }) {
        if item.message.is_delivery {
            continue;
        }
        if let Some(window_end) = item.fact.window.as_ref().filter(|w| w.until < now) {
            expired.push((item, window_end.until, window_end.kind.label()));
            continue;
        }
        let (mut signal, found) = inputs.histories.score(item, tz);
        let is_breakthrough = inputs
            .importance
            .get(&item.message.id)
            .is_some_and(|imp| imp.breakthrough && imp.dismissed_at.is_none());
        if is_breakthrough {
            signal = Signal::NeedsYou;
        }
        let fresh_from = if item.message.date <= window.at {
            window.previous
        } else {
            window.at
        };
        if signal.is_change() && item.message.date <= fresh_from {
            signal = Signal::Routine;
        }
        let scored = Scored {
            item,
            signal,
            delta: found,
        };
        if item.message.date <= window.at || is_breakthrough {
            digest_scored.push(scored);
        } else {
            since_scored.push(scored);
        }
    }

    let digest_ctx = LineContext {
        inputs,
        digest_label: &cut_label,
        digest_at: window.at,
        todo_by_thread: &todo_by_thread,
    };
    let (mut lines, muted, changes_only) = build_lines(digest_scored, &digest_ctx, window.at);
    if inputs.scope.source_key.is_none() {
        lines.extend(
            inputs
                .deliveries
                .iter()
                .filter(|d| {
                    inputs
                        .scope
                        .account_id
                        .as_ref()
                        .is_none_or(|account| &d.account_id == account)
                })
                .filter_map(|d| {
                    let mut line = parcel_line(d, window.previous, inputs.todos, now, tz)?;
                    line.auto_todo = match line
                        .todo_id
                        .as_ref()
                        .and_then(|id| inputs.todos.iter().find(|todo| &todo.id == id))
                    {
                        Some(todo) => super::alert_todos::created_note(todo),
                        None if line.section == UpdateSectionData::NeedsALook => {
                            inputs.parcel_notes.get(&d.id).cloned()
                        }
                        None => None,
                    };
                    let held: Vec<_> = inputs
                        .items
                        .iter()
                        .filter(|item| {
                            item.message.is_delivery
                                && item.message.account_id == d.account_id
                                && inputs
                                    .delivery_sources
                                    .get(&d.id)
                                    .is_some_and(|ids| ids.contains(&item.message.id))
                        })
                        .collect();
                    line.message_ids = held.iter().map(|item| item.message.id.clone()).collect();
                    line.count = super::display_count::count(held.len());
                    if let Some(item) = held.last() {
                        line.why = format!("Here because: {}.", item.reason);
                    }
                    Some(line)
                }),
        );
    }
    let mut suggested: HashSet<(AccountId, String)> = HashSet::new();
    for line in &mut lines {
        if suggested.insert((line.account_id.clone(), line.source_key.clone())) {
            line.suggestion = mute_suggestion(line, inputs.sources, now);
        }
    }
    let mut needs_a_look = Vec::new();
    let mut changed = Vec::new();
    let mut routine = Vec::new();
    for line in lines {
        match line.section {
            UpdateSectionData::NeedsALook => needs_a_look.push(line),
            UpdateSectionData::Changed => changed.push(line),
            UpdateSectionData::Routine => routine.push(line),
        }
    }
    sort_lines(&mut needs_a_look, UpdateSectionData::NeedsALook);
    sort_lines(&mut changed, UpdateSectionData::Changed);
    sort_lines(&mut routine, UpdateSectionData::Routine);

    let since_ctx = LineContext {
        inputs,
        digest_label: &next_time,
        digest_at: window.next,
        todo_by_thread: &todo_by_thread,
    };
    let since_count = since_scored.len();
    let mut since_lines = since_lines(since_scored, &since_ctx);
    since_lines.sort_by_key(|line| std::cmp::Reverse(line.latest_at));
    let since_sources: HashSet<(&AccountId, &str)> = since_lines
        .iter()
        .map(|line| (&line.account_id, line.source_key.as_str()))
        .collect();

    let shown = || needs_a_look.iter().chain(&changed).chain(&routine);
    let line_count = needs_a_look.len() + changed.len() + routine.len();
    let empty_state = (line_count == 0).then(|| {
        if inputs.never_had_any {
            updates_copy::NEVER_HAD_ANY.to_string()
        } else if since_count == 0 {
            updates_copy::CLEAR_FOR_NOW
                .replace("{cut}", &day_time_label(window.at, now, tz))
                .replace("{next}", &next_label)
        } else {
            format!("The {cut_label} digest is clear. Next digest at {next_label}.")
        }
    });
    let since_last_look = inputs.last_seen.map_or(0, |seen| {
        expired
            .iter()
            .filter(|(item, until, _)| *until > seen && *until > item.message.date)
            .count()
    });
    let expired_list = if inputs.scope.list_expired {
        expired
            .iter()
            .map(|(item, until, kind)| UpdateExpiredData {
                account_id: item.message.account_id.clone(),
                message_id: item.message.id.clone(),
                thread_id: item.message.thread_id.clone(),
                source_name: item.fact.source_name.clone(),
                fact: item.fact.text.clone(),
                kind: (*kind).to_string(),
                expired_at: *until,
            })
            .collect()
    } else {
        Vec::new()
    };
    let rows = PageRows {
        shown: shown().flat_map(|line| &line.message_ids).collect(),
        line: inputs.scope.line_id.as_deref().map(|id| {
            shown()
                .filter(|line| line.id == id)
                .flat_map(|line| &line.message_ids)
                .collect()
        }),
    };
    let selection = select(
        inputs.items,
        inputs.scope,
        inputs.deliveries,
        inputs.delivery_sources,
        window.at,
        &rows,
        &todo_by_thread.keys().copied().collect(),
    );
    let hidden_line = hidden_line(
        selection.hidden,
        muted,
        changes_only,
        expired
            .iter()
            .filter(|(item, _, _)| item.message.date <= window.at)
            .count(),
    );
    let all_sources: HashSet<(&AccountId, &str)> = inputs
        .items
        .iter()
        .map(|item| (&item.message.account_id, item.fact.source_key.as_str()))
        .collect();
    let muted_total = inputs
        .sources
        .values()
        .filter(|row| row.setting == UpdateSourceSettingData::Muted.as_str())
        .count();

    let message_count = super::display_count::count(selection.shown_count);
    let source_count = super::display_count::count(selection.source_count);
    let headline = headline(
        needs_a_look.len(),
        changed.len(),
        message_count,
        source_count,
    );
    let (let_go_line, let_go_detail) = if selection.message_ids.is_empty() {
        (None, None)
    } else {
        let text = let_go_text(
            message_count,
            source_count,
            selection.hidden,
            selection.in_todo,
        );
        (Some(text.line), text.detail)
    };

    let digest = UpdatesDigestData {
        generated_at: now,
        header: updates_copy::HEADER.to_string(),
        cut: UpdatesCutData {
            at: window.at,
            title: digest_title(window.at, now, tz),
            label: cut_label.clone(),
            previous_at: window.previous,
            next_at: window.next,
            next_label: next_label.clone(),
            cuts: inputs.cuts.labels(),
        },
        headline,
        message_count,
        source_count,
        since: UpdatesSinceData {
            label: format!("arriving for {next_label}"),
            message_count: super::display_count::count(since_count),
            source_count: super::display_count::count(since_sources.len()),
            lines: since_lines,
        },
        needs_a_look,
        changed,
        routine,
        hidden_line,
        expired_line: (since_last_look > 0)
            .then(|| format!("{since_last_look} expired since you last looked.")),
        expired_count: super::display_count::count(since_last_look),
        expired: expired_list,
        let_go_line,
        let_go_detail,
        selection_token: selection.token.clone(),
        clock_times: ClockTimeData::list([window.at, window.next], tz),
        empty_state,
        source_total: super::display_count::count(all_sources.len()),
        muted_total: super::display_count::count(muted_total),
    };
    (digest, selection)
}
