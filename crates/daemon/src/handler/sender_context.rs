use super::desk_lanes::is_outbound;
use super::mail_kind::{self, SenderKind};
use crate::state::AppState;
use mxr_core::id::{AccountId, MessageId, ThreadId};
use mxr_store::{DeskContact, DeskMessage, ScreenerDisposition};
use std::collections::{HashMap, HashSet};

pub(super) async fn self_matcher(
    state: &AppState,
    account_id: &AccountId,
) -> Result<impl Fn(&str) -> bool, super::HandlerError> {
    let owned = state.owned_addresses(account_id).await?;
    Ok(move |email: &str| owned.contains(email))
}

pub(super) async fn attach_histories<'a>(
    state: &AppState,
    account_id: &AccountId,
    contacts: &mut HashMap<String, DeskContact>,
    from: impl Iterator<Item = &'a str>,
) -> Result<(), super::HandlerError> {
    let mut senders: Vec<String> = from
        .filter(|email| {
            contacts
                .get(&email.to_ascii_lowercase())
                .is_none_or(|contact| contact.total_outbound == 0)
        })
        .map(str::to_string)
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    if senders.is_empty() {
        return Ok(());
    }
    senders.sort_unstable();
    for (email, history) in state.store.sender_histories(account_id, &senders).await? {
        if let Some(contact) = contacts.get_mut(&email) {
            if history.subjects.len() >= contact.history.subjects.len() {
                contact.history = history;
            }
        }
    }
    Ok(())
}

const SENDER_FACTS_VERSION: u8 = 1;

pub(super) async fn sender_fact_digests(
    state: &AppState,
    account_id: &AccountId,
    senders: &[mxr_store::UnsettledSender],
) -> Result<Vec<(String, i64, String)>, super::HandlerError> {
    let emails: Vec<String> = senders.iter().map(|sender| sender.email.clone()).collect();
    let mut contacts: HashMap<String, DeskContact> = state
        .store
        .desk_contacts(account_id, &emails)
        .await?
        .into_iter()
        .map(|contact| (contact.email.to_ascii_lowercase(), contact))
        .collect();
    let never_written: Vec<String> = emails
        .iter()
        .filter(|email| {
            contacts
                .get(*email)
                .is_some_and(|contact| contact.total_outbound == 0)
        })
        .cloned()
        .collect();
    let spellings = state
        .store
        .sender_spellings(account_id, &never_written)
        .await?;
    let spelt_one_way: Vec<String> = spellings
        .values()
        .filter(|spelt| spelt.len() == 1)
        .flatten()
        .cloned()
        .collect();
    attach_histories(
        state,
        account_id,
        &mut contacts,
        spelt_one_way.iter().map(String::as_str),
    )
    .await?;
    let written_to = state
        .store
        .addresses_written_to(account_id, &emails)
        .await?;
    Ok(senders
        .iter()
        .map(|sender| {
            let facts = mail_kind::SenderFacts::of(contacts.get(&sender.email));
            let digest = if spellings
                .get(&sender.email)
                .is_some_and(|spelt| spelt.len() > 1)
            {
                format!("{SENDER_FACTS_VERSION}:spellings:{}", sender.revision)
            } else {
                format!(
                    "{SENDER_FACTS_VERSION}:{}:{}:{}",
                    u8::from(facts.wrote_to),
                    u8::from(facts.templated),
                    u8::from(facts.wrote_to || written_to.contains(&sender.email)),
                )
            };
            (sender.email.clone(), sender.revision, digest)
        })
        .collect())
}

pub(super) struct Senders {
    pub asks: HashMap<MessageId, mxr_store::AskSummary>,
    pub assessments: HashMap<MessageId, mxr_core::assessment::MailAssessment>,
    pub contacts: HashMap<String, DeskContact>,
    pub written_to: HashSet<String>,
    pub screener: HashMap<String, ScreenerDisposition>,
    pub moves: HashMap<MessageId, SenderKind>,
    pub treatments: HashMap<MessageId, (String, String)>,
    pub corrections: Vec<mail_judge::Correction>,
}

impl Senders {
    pub(super) async fn load_raw(
        state: &AppState,
        account_id: &AccountId,
        messages: &[DeskMessage],
    ) -> Result<Self, super::HandlerError> {
        Self::load_context(state, account_id, messages, true).await
    }

    pub(super) async fn load_context(
        state: &AppState,
        account_id: &AccountId,
        messages: &[DeskMessage],
        observe_written_to: bool,
    ) -> Result<Self, super::HandlerError> {
        let mut emails: Vec<String> = messages
            .iter()
            .flat_map(|m| {
                std::iter::once(m.from.email.to_ascii_lowercase())
                    .chain(m.to.iter().map(|a| a.email.to_ascii_lowercase()))
            })
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();
        emails.sort_unstable();
        let mut contacts = state
            .store
            .desk_contacts(account_id, &emails)
            .await?
            .into_iter()
            .map(|contact| (contact.email.to_ascii_lowercase(), contact))
            .collect();
        attach_histories(
            state,
            account_id,
            &mut contacts,
            messages
                .iter()
                .filter(|m| m.direction != "outbound")
                .filter(|m| observe_written_to || m.evidence.headers.bulk)
                .map(|m| m.from.email.as_str()),
        )
        .await?;
        let screener = state
            .store
            .list_screener_decisions(account_id)
            .await?
            .into_iter()
            .map(|decision| {
                (
                    decision.sender_email.to_ascii_lowercase(),
                    decision.disposition,
                )
            })
            .collect();
        let moves = state
            .store
            .arrival_moves_in_force(account_id)
            .await?
            .into_iter()
            .filter_map(|(id, mode)| Some((id, mail_kind::kind_for_stored_mode(&mode)?)))
            .collect();
        let learned_rows = state
            .store
            .active_learned_corrections(account_id, &emails)
            .await?;
        let corrections: Vec<mail_judge::Correction> = learned_rows
            .into_iter()
            .filter_map(|(_, to_mode, profile_json)| {
                let pile = match to_mode.as_str() {
                    "messages" => mail_judge::Pile::Messages,
                    "updates" => mail_judge::Pile::Notices,
                    "reading" => mail_judge::Pile::Newsletters,
                    _ => return None,
                };
                let profile: mail_judge::Profile = serde_json::from_str(&profile_json).ok()?;
                Some(mail_judge::Correction { profile, pile })
            })
            .collect();
        Ok(Self {
            asks: HashMap::new(),
            assessments: HashMap::new(),
            written_to: if observe_written_to {
                state
                    .store
                    .addresses_written_to(account_id, &emails)
                    .await?
            } else {
                HashSet::new()
            },
            contacts,
            screener,
            moves,
            treatments: state.store.rule_treatments(account_id).await?,
            corrections,
        })
    }

    pub(super) fn pending_threads(
        &self,
        messages: &[DeskMessage],
        is_self: &dyn Fn(&str) -> bool,
    ) -> HashSet<ThreadId> {
        messages
            .iter()
            .filter(|m| {
                !self.asks.contains_key(&m.id)
                    || (!is_outbound(m, is_self) && !self.assessments.contains_key(&m.id))
            })
            .map(|m| m.thread_id.clone())
            .collect()
    }

    pub(super) fn signals<'a>(
        &'a self,
        message: &'a DeskMessage,
        is_self: &dyn Fn(&str) -> bool,
    ) -> mail_kind::KindSignals<'a> {
        let email = message.from.email.to_ascii_lowercase();
        let mut signals = super::desk_lanes::desk_signals(
            message,
            self.contacts.get(&email),
            self.screener.get(&email).copied(),
            self.moves.get(&message.id).copied(),
            is_self,
        );
        signals.treatment = self
            .treatments
            .get(&message.id)
            .and_then(|(mode, name)| Some((mail_kind::kind_for_stored_mode(mode)?, name.as_str())));
        signals.written_to |= self.written_to.contains(&email);
        signals.assessment = self.assessments.get(&message.id);
        signals.corrections = &self.corrections;
        signals
    }

    pub(super) fn kept_in_messages(
        &self,
        message: &DeskMessage,
        is_self: &dyn Fn(&str) -> bool,
    ) -> bool {
        if let Some(home) = self.assessments.get(&message.id) {
            let classification = mail_kind::stored_classification(home);
            return classification.kind == SenderKind::Person
                && matches!(
                    classification.rule,
                    mxr_protocol::KindRuleData::CustomRule
                        | mxr_protocol::KindRuleData::Moved
                        | mxr_protocol::KindRuleData::Decision
                );
        }
        mail_kind::kept_in_messages(&self.signals(message, is_self))
    }

    pub(super) fn answers(&self, message: &DeskMessage, is_self: &dyn Fn(&str) -> bool) -> bool {
        !is_outbound(message, is_self) && mail_kind::human_response(&self.signals(message, is_self))
    }
}
