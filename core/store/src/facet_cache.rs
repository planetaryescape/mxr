use mxr_core::assessment::MailAssessment;
use mxr_core::{AccountId, MessageId};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::AskSummary;

const MAX_MESSAGES: usize = 32_768;

#[derive(Debug, Clone, Default)]
pub(crate) struct MessageFacets {
    pub home: Option<MailAssessment>,
    pub asks: Option<AskSummary>,
}

#[derive(Debug, Default)]
pub(crate) struct FacetCache {
    held: Mutex<Held>,
}

#[derive(Debug, Default)]
struct Held {
    inputs: u64,
    context: String,
    messages: usize,
    accounts: HashMap<AccountId, HashMap<MessageId, Arc<MessageFacets>>>,
}

impl FacetCache {
    fn held(&self) -> MutexGuard<'_, Held> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn known(
        &self,
        inputs: u64,
        context: &str,
        account: &AccountId,
        ids: &[MessageId],
    ) -> HashMap<MessageId, Arc<MessageFacets>> {
        let held = self.held();
        if held.inputs != inputs || held.context != context {
            return HashMap::new();
        }
        let Some(known) = held.accounts.get(account) else {
            return HashMap::new();
        };
        ids.iter()
            .filter_map(|id| Some((id.clone(), Arc::clone(known.get(id)?))))
            .collect()
    }

    pub(crate) fn remember(
        &self,
        inputs: u64,
        context: &str,
        account: &AccountId,
        read: &HashMap<MessageId, Arc<MessageFacets>>,
    ) {
        let mut held = self.held();
        if held.inputs > inputs {
            return;
        }
        if held.inputs != inputs || held.context != context {
            *held = Held {
                inputs,
                context: context.to_string(),
                ..Held::default()
            };
        }
        if held.messages + read.len() > MAX_MESSAGES {
            return;
        }
        let known = held.accounts.entry(account.clone()).or_default();
        let before = known.len();
        known.extend(
            read.iter()
                .map(|(id, facets)| (id.clone(), Arc::clone(facets))),
        );
        let added = known.len() - before;
        held.messages += added;
    }

    pub(crate) fn clear(&self) {
        *self.held() = Held::default();
    }
}
