use super::mail_kind::{self, KindSignals};
use super::mailbox_accounts::{scoped_accounts, scoped_cached_accounts};
use super::mode_marks::mark_name;
use super::mode_rules::mark_covers;
use super::{HandlerError, HandlerResult};
use crate::state::AppState;
use chrono::Utc;
use futures::{StreamExt, TryStreamExt};
use mxr_core::id::{AccountId, MessageId, ThreadId};
use mxr_core::types::{MessageDirection, OwnedAddresses, UnsubscribeMethod};
use mxr_core::MessageFlags;
use mxr_protocol::{
    MailKindData, MailPlaceData, ModeKindData, PlaceBundleData, PlaceMessageData, ResponseData,
    SenderKindData, SweepPreviewData, SweepSenderData,
};
use mxr_store::{DeskContact, DeskDismissal, PlaceMessage, ScreenerDecision, ScreenerDisposition};
use parking_lot::Mutex;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

const SWEEP_SAMPLE_SUBJECTS: usize = 5;
const MAX_MESSAGES_PER_BUNDLE: u32 = 200;
const MAX_BUNDLES_PER_PAGE: u32 = 500;

const fn place_kind(place: MailPlaceData) -> SenderKindData {
    match place {
        MailPlaceData::Reading => SenderKindData::Reading,
        MailPlaceData::PaperTrail => SenderKindData::PaperTrail,
    }
}

pub(super) struct AccountKinds {
    assessments: HashMap<MessageId, mxr_core::assessment::MailAssessment>,
    released: HashSet<MessageId>,
    decisions: HashMap<String, ScreenerDisposition>,
    contacts: HashMap<String, DeskContact>,
    written_to: HashSet<String>,
    moves: HashMap<MessageId, mail_kind::SenderKind>,
    treatments: HashMap<MessageId, (String, String)>,
    owned: OwnedAddresses,
}

impl AccountKinds {
    pub(super) async fn load(
        state: &AppState,
        account_id: &AccountId,
        candidates: &[PlaceMessage],
    ) -> Result<Self, HandlerError> {
        let store = &state.store;
        let invites: Vec<_> = candidates
            .iter()
            .filter(|m| m.is_invite)
            .map(|m| m.id.clone())
            .collect();
        let released =
            super::home_projection::released_specialists(state, account_id, &invites, Utc::now())
                .await?;
        let ids: Vec<_> = candidates.iter().map(|m| m.id.clone()).collect();
        let (mut assessments, asks) = store
            .assessment_facets_for_messages(account_id, &ids)
            .await?;
        let mut pending: Vec<_> = candidates
            .iter()
            .filter(|m| {
                asks.get(&m.id)
                    .is_none_or(|a| !a.owner_authored && !assessments.contains_key(&m.id))
            })
            .map(|m| m.thread_id.clone())
            .collect();
        pending.sort_by_key(mxr_core::ThreadId::as_str);
        pending.dedup();
        if !pending.is_empty() {
            for chunk in pending.chunks(super::mode_marks::MEMBERSHIP_MAX_THREADS) {
                super::assessments::materialize_thread_ids(state, account_id, chunk).await?;
            }
            let pending_threads: HashSet<&mxr_core::ThreadId> = pending.iter().collect();
            let pending_ids: Vec<_> = candidates
                .iter()
                .filter(|m| pending_threads.contains(&m.thread_id))
                .map(|m| m.id.clone())
                .collect();
            let (refreshed, _) = store
                .assessment_facets_for_messages(account_id, &pending_ids)
                .await?;
            for id in &pending_ids {
                assessments.remove(id);
            }
            assessments.extend(refreshed);
        }
        let senders: Vec<String> = candidates
            .iter()
            .filter(|m| !assessments.contains_key(&m.id))
            .map(|m| m.from_email.clone())
            .collect();
        let needs_raw = !senders.is_empty();
        let decisions = if needs_raw {
            store
                .list_screener_decisions(account_id)
                .await?
                .into_iter()
                .map(|d| (d.sender_email.to_ascii_lowercase(), d.disposition))
                .collect()
        } else {
            HashMap::new()
        };
        let mut lowered: Vec<String> = senders
            .iter()
            .map(|email| email.to_ascii_lowercase())
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();
        lowered.sort_unstable();
        let mut contacts: HashMap<String, DeskContact> = store
            .desk_contacts(account_id, &lowered)
            .await?
            .into_iter()
            .map(|contact| (contact.email.to_ascii_lowercase(), contact))
            .collect();
        super::desk::attach_histories(
            state,
            account_id,
            &mut contacts,
            senders.iter().map(String::as_str),
        )
        .await?;
        let written_to = store.addresses_written_to(account_id, &lowered).await?;
        let moves = if needs_raw {
            store
                .arrival_moves_in_force(account_id)
                .await?
                .into_iter()
                .filter_map(|(id, mode)| Some((id, mail_kind::kind_for_stored_mode(&mode)?)))
                .collect()
        } else {
            HashMap::new()
        };
        let owned = state.owned_addresses(account_id).await?;
        Ok(Self {
            assessments,
            released,
            decisions,
            contacts,
            written_to,
            moves,
            treatments: if needs_raw {
                state.store.rule_treatments(account_id).await?
            } else {
                HashMap::new()
            },
            owned,
        })
    }

    pub(super) fn has_assessment(&self, message: &PlaceMessage) -> bool {
        self.assessments.contains_key(&message.id)
    }

    pub(super) fn description(&self, message: &PlaceMessage) -> Option<MailKindData> {
        self.assessments
            .get(&message.id)
            .map(mail_kind::describe_assessment)
    }

    pub(super) fn homes(&self, message: &PlaceMessage) -> Vec<MailKindData> {
        self.assessments
            .get(&message.id)
            .map(|assessment| mail_kind::describe_homes(assessment).collect())
            .unwrap_or_default()
    }

    pub(super) fn classification(&self, message: &PlaceMessage) -> mail_kind::Classification {
        self.assessments.get(&message.id).map_or_else(
            || mail_kind::classify(&self.signals(message)),
            mail_kind::stored_classification,
        )
    }

    pub(super) fn is_self(&self, email: &str) -> bool {
        self.owned.contains(email)
    }

    pub(super) fn signals<'a>(&'a self, message: &'a PlaceMessage) -> KindSignals<'a> {
        let key = message.from_email.to_ascii_lowercase();
        KindSignals {
            assessment: self.assessments.get(&message.id),
            evidence: &message.evidence,
            recipients: message.to.len() + message.cc.len(),
            reply_request: mail_kind::directed_to_owner(&message.to, &message.evidence, &|email| {
                self.is_self(email)
            }),
            email: &message.from_email,
            from_name: message.from_name.as_deref().unwrap_or_default(),
            subject: &message.subject,
            has_list_id: message
                .list_id
                .as_deref()
                .and_then(mxr_core::mail_evidence::normalize_list_id)
                .is_some()
                || message.evidence.headers.list_id.is_some(),
            has_unsubscribe: message.evidence.headers.unsubscribe
                || !matches!(message.unsubscribe, UnsubscribeMethod::None),
            is_delivery: message.is_delivery,
            is_invite: message.is_invite,
            sender: mail_kind::SenderFacts::of(self.contacts.get(&key)),
            decision: self.decisions.get(&key).copied(),
            written_to: self.written_to.contains(&key),
            addressed: super::desk_lanes::addressed_to_you(&message.to, &|email: &str| {
                self.is_self(email)
            }),
            copied: super::desk_lanes::addressed_to_you(&message.cc, &|email: &str| {
                self.is_self(email)
            }),
            moved: self.moves.get(&message.id).copied(),
            treatment: self.treatments.get(&message.id).and_then(|(mode, name)| {
                Some((mail_kind::kind_for_stored_mode(mode)?, name.as_str()))
            }),
            corrections: &[],
        }
    }

    pub(super) fn is_outbound(&self, message: &PlaceMessage) -> bool {
        message.direction == "outbound"
            || (message.direction != "inbound"
                && MessageDirection::for_message(self.is_self(&message.from_email), message.flags)
                    == MessageDirection::Outbound)
    }
}

pub(super) struct Placed {
    pub message: PlaceMessage,
    pub kind: MailKindData,
    pub in_messages: bool,
}

pub(super) struct PlacedInbox {
    pub mail: Vec<Placed>,
    pub people_threads: HashMap<AccountId, Vec<mxr_core::ThreadId>>,
    pub released_threads: HashSet<mxr_core::ThreadId>,
}

async fn placed_here_and_elsewhere(
    state: &AppState,
    accounts: &[AccountId],
    place: MailPlaceData,
    sender_email: Option<&str>,
) -> Result<(Vec<Placed>, HashSet<MessageId>), HandlerError> {
    let mut placed = placed_inbox(state, accounts, sender_email).await?;
    placed.retain(|item| item.message.in_inbox);
    let modes = [ModeKindData::Updates, ModeKindData::Reading];
    let placed = without_done(state, accounts, &modes, placed).await?;
    let mut read = HashMap::new();
    for account in accounts {
        read.insert(
            account.clone(),
            state
                .store
                .mode_done_marks(
                    account,
                    mark_name(ModeKindData::Messages).unwrap_or_default(),
                )
                .await?,
        );
    }
    let in_messages = |item: &Placed| {
        item.in_messages
            && !read
                .get(&item.message.account_id)
                .and_then(|marks| marks.get(&item.message.thread_id))
                .is_some_and(|mark| mark.saw(item.message.date, &item.message.id))
    };
    let kind = place_kind(place);
    let elsewhere = placed
        .iter()
        .filter(|item| item.kind.kind != kind || in_messages(item))
        .map(|item| item.message.id.clone())
        .collect();
    let here = placed
        .into_iter()
        .filter(|item| item.kind.kind == kind)
        .collect();
    Ok((here, elsewhere))
}

async fn place_messages(
    state: &AppState,
    accounts: &[AccountId],
    place: MailPlaceData,
    sender_email: Option<&str>,
) -> Result<Vec<Placed>, HandlerError> {
    let kind = place_kind(place);
    let mode = match place {
        MailPlaceData::Reading => ModeKindData::Reading,
        MailPlaceData::PaperTrail => ModeKindData::Updates,
    };
    let placed: Vec<Placed> = placed_inbox(state, accounts, sender_email)
        .await?
        .into_iter()
        .filter(|placed| placed.kind.kind == kind)
        .collect();
    without_done(state, accounts, &[mode], placed).await
}

pub(super) async fn without_done(
    state: &AppState,
    accounts: &[AccountId],
    modes: &[ModeKindData],
    placed: Vec<Placed>,
) -> Result<Vec<Placed>, HandlerError> {
    let mut marks: HashMap<(AccountId, &'static str), HashMap<ThreadId, DeskDismissal>> =
        HashMap::new();
    for account in accounts {
        for &mode in modes {
            let name = mark_name(mode).unwrap_or_default();
            marks.insert(
                (account.clone(), name),
                state.store.mode_done_marks(account, name).await?,
            );
        }
    }
    let mut threads: HashMap<(AccountId, ThreadId, SenderKindData), Vec<Placed>> = HashMap::new();
    for item in placed {
        let key = (
            item.message.account_id.clone(),
            item.message.thread_id.clone(),
            item.kind.kind,
        );
        threads.entry(key).or_default().push(item);
    }
    let mut kept = Vec::new();
    for ((account, thread, kind), items) in threads {
        let mode = match kind {
            SenderKindData::PaperTrail => ModeKindData::Updates,
            SenderKindData::Reading => ModeKindData::Reading,
            _ => {
                kept.extend(items);
                continue;
            }
        };
        let name = mark_name(mode).unwrap_or_default();
        let covered = marks
            .get(&(account, name))
            .and_then(|marks| marks.get(&thread))
            .is_some_and(|mark| {
                mark_covers(
                    mark,
                    items
                        .iter()
                        .map(|item| (item.message.date, &item.message.id)),
                )
            });
        if !covered {
            kept.extend(items);
        }
    }
    Ok(kept)
}

pub(super) async fn placed_inbox(
    state: &AppState,
    accounts: &[AccountId],
    sender_email: Option<&str>,
) -> Result<Vec<Placed>, HandlerError> {
    Ok(scan_inbox(state, accounts, sender_email).await?.mail)
}

pub(super) async fn scan_inbox(
    state: &AppState,
    accounts: &[AccountId],
    sender_email: Option<&str>,
) -> Result<PlacedInbox, HandlerError> {
    let mut placed = Vec::new();
    let mut people_threads = HashMap::new();
    let mut released_threads = HashSet::new();
    let mut scans = futures::stream::iter(accounts.iter().cloned())
        .map(|account_id| async move {
            let candidates = state.store.mode_candidates(&account_id).await?;
            let kinds = AccountKinds::load(state, &account_id, &candidates).await?;
            let mut placed = Vec::new();
            let mut people_threads = Vec::new();
            let mut seen_people = HashSet::new();
            let released: HashSet<_> = candidates
                .iter()
                .filter(|message| kinds.released.contains(&message.id))
                .map(|message| message.thread_id.clone())
                .collect();
            for message in candidates {
                if message.snoozed
                    || !same_sender(&message, sender_email)
                    || kinds.is_outbound(&message)
                    || !kinds.has_assessment(&message)
                {
                    continue;
                }
                let homes = kinds.homes(&message);
                let in_messages = homes.iter().any(|home| home.kind == SenderKindData::People);
                if message.in_inbox && in_messages && seen_people.insert(message.thread_id.clone())
                {
                    people_threads.push(message.thread_id.clone());
                }
                if kinds.released.contains(&message.id) {
                    continue;
                }
                for kind in homes.into_iter().filter(|home| {
                    matches!(
                        home.kind,
                        SenderKindData::Reading | SenderKindData::PaperTrail
                    )
                }) {
                    placed.push(Placed {
                        message: message.clone(),
                        kind,
                        in_messages,
                    });
                }
            }
            Ok::<_, HandlerError>((account_id, placed, people_threads, released))
        })
        .buffered(3);
    while let Some((account, mail, threads, released)) = scans.try_next().await? {
        placed.extend(mail);
        released_threads.extend(released);
        if !threads.is_empty() {
            people_threads.insert(account, threads);
        }
    }
    Ok(PlacedInbox {
        mail: placed,
        people_threads,
        released_threads,
    })
}

fn same_sender(message: &PlaceMessage, sender_email: Option<&str>) -> bool {
    sender_email.is_none_or(|wanted| {
        message
            .from_email
            .trim()
            .eq_ignore_ascii_case(wanted.trim())
    })
}

fn newest_first(a: &Placed, b: &Placed) -> std::cmp::Ordering {
    b.message
        .date
        .cmp(&a.message.date)
        .then_with(|| b.message.seq.cmp(&a.message.seq))
}

fn non_empty(name: Option<&String>) -> Option<String> {
    name.filter(|n| !n.trim().is_empty()).cloned()
}

#[derive(Debug, Clone, Copy)]
pub(super) struct PlacePage {
    pub limit: u32,
    pub offset: u32,
    pub messages_per_bundle: u32,
    pub message_offset: u32,
}

pub(super) async fn list_place(
    state: &AppState,
    place: MailPlaceData,
    account_id: Option<&AccountId>,
    sender_email: Option<&str>,
    page: PlacePage,
) -> HandlerResult {
    let PlacePage {
        limit,
        offset,
        messages_per_bundle,
        message_offset,
    } = page;
    let started = std::time::Instant::now();
    let accounts = scoped_cached_accounts(state, account_id).await?;
    let placed = place_messages(state, &accounts, place, sender_email).await?;
    let total_messages = placed.len() as u32;

    let mut grouped: HashMap<(AccountId, String), Vec<Placed>> = HashMap::new();
    for item in placed {
        let key = (
            item.message.account_id.clone(),
            item.message.from_email.to_ascii_lowercase(),
        );
        grouped.entry(key).or_default().push(item);
    }
    let per_bundle = messages_per_bundle.min(MAX_MESSAGES_PER_BUNDLE) as usize;
    let mut bundles: Vec<PlaceBundleData> = grouped
        .into_values()
        .filter_map(|mut items| {
            items.sort_by(newest_first);
            let newest = items.first()?;
            let bundle_kind = newest.kind.clone();
            let newest_at = newest.message.date;
            let newest_subject = newest.message.subject.clone();
            let account_id = newest.message.account_id.clone();
            let sender_email = newest.message.from_email.to_ascii_lowercase();
            let sender_name = items
                .iter()
                .find_map(|item| non_empty(item.message.from_name.as_ref()));
            let unread_count = items
                .iter()
                .filter(|item| !item.message.flags.contains(MessageFlags::READ))
                .count() as u32;
            let pinned_count = items.iter().filter(|item| item.message.pinned).count() as u32;
            let message_count = items.len() as u32;
            items.sort_by_key(|item| !item.message.pinned);
            let messages = items
                .iter()
                .skip(message_offset as usize)
                .take(per_bundle)
                .map(|item| PlaceMessageData {
                    message_id: item.message.id.clone(),
                    thread_id: item.message.thread_id.clone(),
                    subject: item.message.subject.clone(),
                    snippet: item.message.snippet.clone(),
                    date: item.message.date,
                    unread: !item.message.flags.contains(MessageFlags::READ),
                    pinned: item.message.pinned,
                    starred: item.message.flags.contains(MessageFlags::STARRED),
                })
                .collect();
            Some(PlaceBundleData {
                account_id,
                sender_email,
                sender_name,
                kind: bundle_kind,
                message_count,
                unread_count,
                pinned_count,
                newest_at,
                newest_subject,
                messages,
            })
        })
        .collect();
    bundles.sort_by(|a, b| {
        b.newest_at
            .cmp(&a.newest_at)
            .then_with(|| a.sender_email.cmp(&b.sender_email))
            .then_with(|| a.account_id.as_str().cmp(&b.account_id.as_str()))
    });
    let total_bundles = bundles.len() as u32;
    let bundles: Vec<PlaceBundleData> = bundles
        .into_iter()
        .skip(offset as usize)
        .take(limit.min(MAX_BUNDLES_PER_PAGE) as usize)
        .collect();
    tracing::debug!(
        ?place,
        accounts = accounts.len(),
        total_messages,
        elapsed_ms = started.elapsed().as_secs_f64() * 1000.0,
        "place listed"
    );
    Ok(ResponseData::Place {
        place,
        account_id: account_id.cloned(),
        bundles,
        total_bundles,
        total_messages,
        generated_at: Utc::now(),
    })
}

pub(super) async fn get_message_kind(state: &AppState, message_id: &MessageId) -> HandlerResult {
    let envelope = state
        .store
        .get_envelope(message_id)
        .await?
        .ok_or_else(|| HandlerError::from(format!("Message not found: {message_id}")))?;
    let thread = state
        .store
        .desk_messages_in_threads(
            &envelope.account_id,
            std::slice::from_ref(&envelope.thread_id),
        )
        .await?;
    let senders = super::desk::Senders::load(state, &envelope.account_id, &thread).await?;
    let own = super::desk::self_matcher(state, &envelope.account_id).await?;
    let message = thread
        .iter()
        .find(|m| &m.id == message_id)
        .ok_or_else(|| HandlerError::from(format!("Message not found: {message_id}")))?;
    if !super::desk_lanes::is_outbound(message, &own)
        && !senders.assessments.contains_key(message_id)
    {
        return Err(HandlerError::ClassificationPending);
    }
    Ok(ResponseData::MessageKind {
        assessment: senders.assessments.get(message_id).cloned(),
        account_id: envelope.account_id,
        message_id: message.id.clone(),
        sender_email: message.from.email.to_ascii_lowercase(),
        mail_kind: mail_kind::describe(&senders.signals(message, &own)),
    })
}

#[derive(Debug, Clone, Copy)]
pub(super) struct AppliedKind {
    pub previous: Option<SenderKindData>,
    pub previous_decided_at: Option<chrono::DateTime<Utc>>,
}

pub(super) async fn apply_sender_kind(
    state: &AppState,
    account_id: &AccountId,
    sender_email: &str,
    kind: Option<SenderKindData>,
    decided_at: Option<chrono::DateTime<Utc>>,
) -> Result<AppliedKind, HandlerError> {
    let sender_email = sender_email.to_string();
    let _change = state.sweep_gate.change([account_id]).await;
    let store = &state.store;
    let existing = store
        .get_screener_decision(account_id, &sender_email)
        .await?;
    let previous = existing
        .as_ref()
        .and_then(|decision| mail_kind::kind_for(decision.disposition));
    let previous_decided_at = existing.as_ref().map(|decision| decision.decided_at);
    match kind {
        Some(kind) => {
            store
                .set_screener_decision(&ScreenerDecision {
                    account_id: account_id.clone(),
                    sender_email: sender_email.clone(),
                    disposition: mail_kind::disposition_for(kind),
                    route_label: existing.and_then(|decision| decision.route_label),
                    decided_at: decided_at.unwrap_or_else(Utc::now),
                })
                .await?;
        }
        None => {
            store
                .delete_screener_decision(account_id, &sender_email)
                .await?;
        }
    }
    Ok(AppliedKind {
        previous,
        previous_decided_at,
    })
}

pub(super) async fn pin_messages(
    state: &AppState,
    message_ids: &[MessageId],
    pinned: bool,
) -> HandlerResult {
    let mut by_account: HashMap<AccountId, Vec<MessageId>> = HashMap::new();
    for id in message_ids {
        if let Some(envelope) = state.store.get_envelope(id).await? {
            by_account
                .entry(envelope.account_id)
                .or_default()
                .push(id.clone());
        }
    }
    let mut changed = 0;
    for (account_id, ids) in by_account {
        let _change = state.sweep_gate.change([&account_id]).await;
        changed += state.store.set_message_pins(&ids, pinned).await?;
    }
    Ok(ResponseData::MessagesPinned {
        changed: changed as u32,
        pinned,
    })
}

#[derive(Default)]
pub(crate) struct SweepGate {
    accounts: Mutex<HashMap<AccountId, Arc<tokio::sync::Mutex<u64>>>>,
    #[cfg(test)]
    pub(crate) before_provider: tokio::sync::Notify,
}

pub(crate) struct SweepChange(Vec<tokio::sync::OwnedMutexGuard<u64>>);

impl Drop for SweepChange {
    fn drop(&mut self) {
        for generation in &mut self.0 {
            **generation = generation.wrapping_add(1);
        }
    }
}

impl SweepGate {
    fn account(&self, account_id: &AccountId) -> Arc<tokio::sync::Mutex<u64>> {
        self.accounts
            .lock()
            .entry(account_id.clone())
            .or_default()
            .clone()
    }

    pub(crate) async fn change<'a>(
        &self,
        accounts: impl IntoIterator<Item = &'a AccountId>,
    ) -> SweepChange {
        let mut ordered: Vec<&AccountId> = accounts.into_iter().collect();
        ordered.sort_by_key(|account| account.as_str());
        ordered.dedup();
        let mut guards = Vec::with_capacity(ordered.len());
        for account_id in ordered {
            guards.push(self.account(account_id).lock_owned().await);
        }
        SweepChange(guards)
    }

    pub(crate) async fn hold(&self, account_id: &AccountId) -> tokio::sync::OwnedMutexGuard<u64> {
        self.account(account_id).lock_owned().await
    }

    async fn generation(&self, account_id: &AccountId) -> u64 {
        *self.account(account_id).lock().await
    }
}

pub(super) struct SweepCheck {
    scope: SweepScope,
    ids: Vec<MessageId>,
    sweepable: HashSet<MessageId>,
    seen: HashMap<AccountId, u64>,
}

impl SweepCheck {
    pub(super) async fn start(
        state: &AppState,
        scope: &SweepScope,
        ids: &[MessageId],
    ) -> Result<Self, HandlerError> {
        let mut seen = HashMap::new();
        for account_id in scoped_accounts(state, scope.account_id.as_ref()).await? {
            let generation = state.sweep_gate.generation(&account_id).await;
            seen.insert(account_id, generation);
        }
        let sweepable = still_sweepable(state, scope, ids).await?;
        Ok(Self {
            scope: scope.clone(),
            ids: ids.to_vec(),
            sweepable,
            seen,
        })
    }

    pub(super) fn kept(&self) -> Vec<MessageId> {
        self.ids
            .iter()
            .filter(|id| self.sweepable.contains(*id))
            .cloned()
            .collect()
    }

    pub(super) async fn allows(
        &mut self,
        state: &AppState,
        account_id: &AccountId,
        generation: u64,
        id: &MessageId,
    ) -> Result<bool, HandlerError> {
        if self.seen.get(account_id) != Some(&generation) {
            self.sweepable = still_sweepable(state, &self.scope, &self.ids).await?;
            self.seen.insert(account_id.clone(), generation);
        }
        Ok(self.sweepable.contains(id))
    }
}

pub(crate) async fn refresh_contacts(state: &AppState, rebuild: bool) -> Result<u32, HandlerError> {
    let accounts: Vec<AccountId> = state
        .store
        .list_accounts()
        .await?
        .into_iter()
        .map(|account| account.id)
        .collect();
    let _change = state.sweep_gate.change(&accounts).await;
    let rows = if rebuild {
        state.store.rebuild_contacts().await?
    } else {
        state.store.refresh_contacts().await?
    };
    crate::chimes::emit_daemon_event(state, mxr_protocol::DaemonEvent::ContactsRefreshed);
    Ok(rows)
}

const SWEEP_PREVIEW_TTL: Duration = Duration::from_secs(10 * 60);
const MAX_SWEEP_PREVIEWS: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct SweepScope {
    pub place: MailPlaceData,
    pub account_id: Option<AccountId>,
    pub sender_email: Option<String>,
}

pub(super) async fn still_sweepable(
    state: &AppState,
    scope: &SweepScope,
    ids: &[MessageId],
) -> Result<HashSet<MessageId>, HandlerError> {
    let allowed: HashSet<MessageId> = ids.iter().cloned().collect();
    Ok(sweep_selection(state, scope, Some(&allowed))
        .await?
        .message_ids
        .into_iter()
        .collect())
}

pub(super) struct SweepPreviewEntry {
    scope: SweepScope,
    pub(super) message_ids: HashSet<MessageId>,
    created: Instant,
}

#[derive(Default)]
pub(crate) struct SweepPreviews {
    entries: Mutex<HashMap<String, SweepPreviewEntry>>,
}

impl SweepPreviews {
    pub(super) fn insert(&self, scope: SweepScope, message_ids: HashSet<MessageId>) -> String {
        let token = uuid::Uuid::now_v7().to_string();
        let mut entries = self.entries.lock();
        entries.retain(|_, entry| entry.created.elapsed() < SWEEP_PREVIEW_TTL);
        while entries.len() >= MAX_SWEEP_PREVIEWS {
            let Some(oldest) = entries
                .iter()
                .min_by_key(|(_, entry)| entry.created)
                .map(|(token, _)| token.clone())
            else {
                break;
            };
            entries.remove(&oldest);
        }
        entries.insert(
            token.clone(),
            SweepPreviewEntry {
                scope,
                message_ids,
                created: Instant::now(),
            },
        );
        token
    }

    pub(super) fn take(
        &self,
        token: &str,
        scope: &SweepScope,
    ) -> Result<SweepPreviewEntry, HandlerError> {
        let mut entries = self.entries.lock();
        match entries.get(token) {
            Some(entry) if entry.created.elapsed() >= SWEEP_PREVIEW_TTL => {
                entries.remove(token);
            }
            Some(entry) if &entry.scope != scope => {
                return Err(HandlerError::from(
                    "sweep: the preview_token belongs to a different sweep".to_string(),
                ));
            }
            Some(_) => {
                if let Some(entry) = entries.remove(token) {
                    return Ok(entry);
                }
            }
            None => {}
        }
        Err(HandlerError::from(
            "sweep: that preview expired or was already used; preview again".to_string(),
        ))
    }
}

pub(super) struct SweepSelection {
    pub(super) message_ids: Vec<MessageId>,
    pub(super) preview: SweepPreviewData,
}

pub(super) async fn sweep_selection(
    state: &AppState,
    scope: &SweepScope,
    allowed: Option<&HashSet<MessageId>>,
) -> Result<SweepSelection, HandlerError> {
    let accounts = scoped_accounts(state, scope.account_id.as_ref()).await?;
    let (placed, elsewhere) =
        placed_here_and_elsewhere(state, &accounts, scope.place, scope.sender_email.as_deref())
            .await?;
    let (pinned, mut selected): (Vec<&Placed>, Vec<&Placed>) =
        placed.iter().partition(|item| item.message.pinned);
    if let Some(allowed) = allowed {
        selected.retain(|item| allowed.contains(&item.message.id));
    }
    let pinned_excluded = pinned.len() as u32;
    let in_place = selected.len();
    selected.retain(|item| !elsewhere.contains(&item.message.id));
    let elsewhere_excluded = (in_place - selected.len()) as u32;
    selected.sort_by(|a, b| newest_first(a, b));

    let mut senders: HashMap<(AccountId, String), SweepSenderData> = HashMap::new();
    for item in &selected {
        let email = item.message.from_email.to_ascii_lowercase();
        let entry = senders
            .entry((item.message.account_id.clone(), email.clone()))
            .or_insert_with(|| SweepSenderData {
                account_id: item.message.account_id.clone(),
                sender_email: email,
                sender_name: None,
                count: 0,
            });
        entry.count += 1;
        if entry.sender_name.is_none() {
            entry.sender_name = non_empty(item.message.from_name.as_ref());
        }
    }
    let mut senders: Vec<SweepSenderData> = senders.into_values().collect();
    senders.sort_by(|a, b| {
        b.count
            .cmp(&a.count)
            .then_with(|| a.sender_email.cmp(&b.sender_email))
    });

    let preview = SweepPreviewData {
        place: scope.place,
        sender_email: scope.sender_email.clone(),
        count: selected.len() as u32,
        pinned_excluded,
        elsewhere_excluded,
        senders,
        sample_subjects: selected
            .iter()
            .take(SWEEP_SAMPLE_SUBJECTS)
            .map(|item| item.message.subject.clone())
            .collect(),
        preview_token: None,
    };
    Ok(SweepSelection {
        message_ids: selected
            .iter()
            .map(|item| item.message.id.clone())
            .collect(),
        preview,
    })
}
