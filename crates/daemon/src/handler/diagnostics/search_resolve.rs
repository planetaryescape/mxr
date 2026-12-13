use super::search_execute::{compile_query, CompiledQuery, INCOMPLETE_NOTICE};
use super::search_fallback::{needs_full_index, SearchError};
use crate::handler::HandlerError;
use crate::state::AppState;
use mxr_core::id::{AccountId, MessageId, ThreadId};
use mxr_protocol::SearchDegradedReason;
use mxr_search::{IndexAvailability, QueryBuilder, ResolveTarget};
use std::collections::{HashMap, HashSet};

const WHAT: &str = "Acting on every search match";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ResolvedSelection {
    pub ids: Vec<MessageId>,
    pub thread_ids: Vec<ThreadId>,
    pub accounts: Vec<(AccountId, u32)>,
}

pub(crate) async fn resolve_search_selection(
    state: &AppState,
    query: &str,
    account_id: Option<&AccountId>,
) -> Result<ResolvedSelection, HandlerError> {
    Ok(resolve(state, query, account_id).await?)
}

async fn resolve(
    state: &AppState,
    query: &str,
    account_id: Option<&AccountId>,
) -> Result<ResolvedSelection, SearchError> {
    let epoch = match state.search.availability() {
        IndexAvailability::Ready { epoch } => epoch,
        IndexAvailability::Stopped => {
            return Err(needs_full_index(SearchDegradedReason::IndexStopped, WHAT))
        }
        IndexAvailability::Rebuilding => {
            return Err(needs_full_index(
                SearchDegradedReason::IndexRebuilding,
                WHAT,
            ))
        }
        IndexAvailability::Incomplete => {
            return Err(SearchError::IndexUnavailable(format!(
                "{WHAT} needs the full index. {INCOMPLETE_NOTICE}"
            )))
        }
    };

    let target = match compile_query(state, query, account_id).await? {
        CompiledQuery::Structured { ast, owed_threads } => {
            ResolveTarget::Ast(QueryBuilder::build_scoped(&ast, account_id, &owed_threads))
        }
        CompiledQuery::TextFallback { .. } => ResolveTarget::Text {
            query: query.to_string(),
            account_id: account_id.map(AccountId::as_str),
        },
    };

    let hits = state.search.resolve_date_desc(target).await.map_err(|e| {
        SearchError::Other(format!("search failed while selecting every match: {e}"))
    })?;
    if !state.search.still_ready(epoch) {
        return Err(SearchError::Other(
            "the search index changed while selecting matches; try again".to_string(),
        ));
    }

    let visible: HashSet<AccountId> = state
        .store
        .list_cached_mail_accounts()
        .await
        .map_err(|e| SearchError::Other(e.to_string()))?
        .into_iter()
        .map(|account| account.id)
        .collect();
    if visible.is_empty() {
        return Ok(ResolvedSelection {
            ids: Vec::new(),
            thread_ids: Vec::new(),
            accounts: Vec::new(),
        });
    }

    let mut live: Vec<(MessageId, AccountId, ThreadId)> = Vec::with_capacity(hits.len());
    for chunk in hits.chunks(2_000) {
        let ids: Vec<MessageId> = chunk.iter().map(|hit| hit.message_id.clone()).collect();
        let homes: HashMap<MessageId, (AccountId, ThreadId)> = state
            .store
            .stored_message_homes(&ids)
            .await
            .map_err(|e| SearchError::Other(e.to_string()))?
            .into_iter()
            .map(|(id, account, thread)| (id, (account, thread)))
            .collect();
        for hit in chunk {
            let Some((account, thread)) = homes.get(&hit.message_id) else {
                continue;
            };
            if visible.contains(account) {
                live.push((hit.message_id.clone(), account.clone(), thread.clone()));
            }
        }
    }

    let mut seen = HashSet::with_capacity(live.len());
    let mut threads = HashSet::new();
    let mut thread_ids = Vec::new();
    let mut per_account: Vec<(AccountId, u32)> = Vec::new();
    let mut ids = Vec::with_capacity(live.len());
    for (message_id, account, thread) in live {
        if !seen.insert(message_id.clone()) {
            continue;
        }
        if threads.insert(thread.clone()) {
            thread_ids.push(thread);
        }
        match per_account.iter_mut().find(|(known, _)| *known == account) {
            Some((_, count)) => *count += 1,
            None => per_account.push((account, 1)),
        }
        ids.push(message_id);
    }
    Ok(ResolvedSelection {
        thread_ids,
        accounts: per_account,
        ids,
    })
}
