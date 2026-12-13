use super::label_resolve::{build_label_name_index, resolve_label_names};
use super::search_fallback::{limited_search, needs_full_index, SearchError};
use super::search_filter::{
    exclude_trash_and_spam_by_default, has_custom_filter, has_negated_semantic_terms,
    matches_structured_filters, semantic_query_plan, ReplyState,
};
use super::{build_execution, ExecutionExplainInput, SearchExecution};
use crate::state::AppState;
use mxr_core::id::{AccountId, MessageId, ThreadId};
use mxr_core::types::{Label, SearchMode, SortOrder};
use mxr_search::query_builder::OwedReplyScope;
use mxr_search::{ast::QueryNode, parse_query, QueryBuilder, SearchPage, SearchResult};
use mxr_semantic::{should_use_semantic, SemanticHit};
use std::collections::{HashMap, HashSet};

use super::{paginate_results, sort_results};
use crate::handler::should_fallback_to_tantivy;
use mxr_protocol::{SearchDegradedReason, SearchExplain};
use mxr_search::IndexAvailability;

#[derive(Clone)]
pub(super) struct SearchExecutionOptions {
    pub(super) limit: usize,
    pub(super) offset: usize,
    pub(super) account_id: Option<AccountId>,
    pub(super) mode: SearchMode,
    pub(super) sort: SortOrder,
    pub(super) explain: bool,
}

const MAX_INDEX_ATTEMPTS: usize = 3;

#[allow(clippy::too_many_arguments)]
pub(super) async fn execute_search(
    state: &AppState,
    query: &str,
    limit: usize,
    offset: usize,
    account_id: Option<&AccountId>,
    mode: SearchMode,
    sort: SortOrder,
    explain: bool,
) -> Result<SearchExecution, SearchError> {
    let options = SearchExecutionOptions {
        limit,
        offset,
        account_id: account_id.cloned(),
        mode,
        sort,
        explain,
    };
    run_search(state, query, &options, false).await
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn execute_search_or_fallback(
    state: &AppState,
    query: &str,
    limit: usize,
    offset: usize,
    account_id: Option<&AccountId>,
    mode: SearchMode,
    sort: SortOrder,
    explain: bool,
) -> Result<SearchExecution, SearchError> {
    let options = SearchExecutionOptions {
        limit,
        offset,
        account_id: account_id.cloned(),
        mode,
        sort,
        explain,
    };
    run_search(state, query, &options, true).await
}

async fn run_search(
    state: &AppState,
    query: &str,
    options: &SearchExecutionOptions,
    limited_ok: bool,
) -> Result<SearchExecution, SearchError> {
    for _ in 0..MAX_INDEX_ATTEMPTS {
        let reason = match state.search.availability() {
            IndexAvailability::Ready { epoch } => {
                let attempt = execute_search_indexed(state, query, options).await;
                if state.search.still_ready(epoch) {
                    return attempt.map_err(SearchError::from);
                }
                continue;
            }
            IndexAvailability::Stopped => SearchDegradedReason::IndexStopped,
            IndexAvailability::Rebuilding => SearchDegradedReason::IndexRebuilding,
            IndexAvailability::Incomplete => {
                return answer_incomplete(state, query, options, limited_ok).await;
            }
        };
        return answer_without_index(state, query, options, reason, limited_ok).await;
    }
    answer_without_index(
        state,
        query,
        options,
        SearchDegradedReason::IndexRebuilding,
        limited_ok,
    )
    .await
}

pub(super) const INCOMPLETE_NOTICE: &str = "Search is limited because the last index rebuild failed. Run `mxr doctor --reindex` or restart the daemon to retry the rebuild.";

async fn answer_incomplete(
    state: &AppState,
    query: &str,
    options: &SearchExecutionOptions,
    limited_ok: bool,
) -> Result<SearchExecution, SearchError> {
    let mut execution = answer_without_index(
        state,
        query,
        options,
        SearchDegradedReason::IndexStopped,
        limited_ok,
    )
    .await?;
    execution.degraded = execution
        .degraded
        .map(|degraded| degraded.with_notice(INCOMPLETE_NOTICE));
    Ok(execution)
}

async fn answer_without_index(
    state: &AppState,
    query: &str,
    options: &SearchExecutionOptions,
    reason: SearchDegradedReason,
    limited_ok: bool,
) -> Result<SearchExecution, SearchError> {
    if limited_ok {
        limited_search(state, query, options, reason).await
    } else {
        Err(needs_full_index(reason, "Counting and grouping matches"))
    }
}

pub(super) enum CompiledQuery {
    Structured {
        ast: QueryNode,
        owed: Option<OwedReplyScope>,
    },
    /// The structured parser rejected the query; the index's free-text parser
    /// takes it instead.
    TextFallback { parse_error: String },
}

pub(super) async fn compile_query(
    state: &AppState,
    query: &str,
    account_id: Option<&AccountId>,
) -> Result<CompiledQuery, String> {
    match parse_query(query) {
        Ok(ast) => {
            let ast = if contains_label(&ast) {
                let labels = collect_labels_for_resolution(state).await;
                resolve_label_names(ast, &build_label_name_index(&labels))
            } else {
                ast
            };
            let ast = exclude_trash_and_spam_by_default(ast);
            let owed = if has_custom_filter(&ast, mxr_search::is_owed_reply_filter) {
                Some(owed_reply_scope(state, account_id).await?)
            } else {
                None
            };
            Ok(CompiledQuery::Structured { ast, owed })
        }
        Err(error) => {
            if should_fallback_to_tantivy(query, &error) {
                Ok(CompiledQuery::TextFallback {
                    parse_error: error.to_string(),
                })
            } else {
                Err(format!("Invalid search query: {error}"))
            }
        }
    }
}

async fn execute_search_indexed(
    state: &AppState,
    query: &str,
    options: &SearchExecutionOptions,
) -> Result<SearchExecution, String> {
    let mut execution = match compile_query(state, query, options.account_id.as_ref()).await? {
        CompiledQuery::Structured { ast, owed } => {
            execute_search_ast(state, &ast, options, owed.as_ref()).await?
        }
        CompiledQuery::TextFallback { parse_error } => {
            let page = lexical_text_search(
                state,
                query,
                options.account_id.as_ref(),
                options.limit,
                options.offset,
                options.sort.clone(),
            )
            .await?;
            let explain = options.explain.then(|| SearchExplain {
                requested_mode: options.mode,
                executed_mode: SearchMode::Lexical,
                semantic_query: None,
                lexical_window: options.limit as u32,
                dense_window: None,
                lexical_candidates: page.results.len() as u32,
                dense_candidates: 0,
                final_results: page.results.len() as u32,
                rrf_k: None,
                notes: vec![format!(
                    "structured parser rejected query ({parse_error}); used Tantivy fallback"
                )],
                results: super::build_explain_results(&page.results, &page.results, &[]),
            });
            SearchExecution {
                results: page.results,
                total: page.total,
                has_more: page.has_more,
                next_offset: page.next_offset,
                executed_mode: SearchMode::Lexical,
                explain,
                degraded: None,
            }
        }
    };
    if options.mode != SearchMode::Lexical {
        filter_to_cached_mail_accounts(state, &mut execution).await?;
    }
    Ok(execution)
}

fn contains_label(node: &QueryNode) -> bool {
    match node {
        QueryNode::Label(_) => true,
        QueryNode::And(left, right) | QueryNode::Or(left, right) => {
            contains_label(left) || contains_label(right)
        }
        QueryNode::Not(inner) => contains_label(inner),
        _ => false,
    }
}

async fn collect_labels_for_resolution(state: &AppState) -> Vec<Label> {
    let accounts = match state.store.list_cached_mail_accounts().await {
        Ok(accounts) => accounts,
        Err(error) => {
            tracing::warn!(
                "label resolution: local account lookup failed ({error}); falling back to verbatim labels"
            );
            return Vec::new();
        }
    };
    let mut labels = Vec::new();
    for account in accounts {
        match state.store.list_labels_by_account(&account.id).await {
            Ok(mut account_labels) => labels.append(&mut account_labels),
            Err(error) => {
                tracing::warn!(
                    account_id = %account.id.as_str(),
                    "label resolution: list_labels_by_account failed ({error})"
                );
            }
        }
    }
    labels
}

async fn owed_reply_scope(
    state: &AppState,
    account_id: Option<&AccountId>,
) -> Result<OwedReplyScope, String> {
    let accounts = state
        .store
        .list_cached_mail_accounts()
        .await
        .map_err(|error| error.to_string())?;
    let mut scope = OwedReplyScope::default();
    for account in accounts {
        if account_id.is_some_and(|id| id != &account.id) {
            continue;
        }
        let ids = state
            .store
            .list_owed_thread_ids(&account.id)
            .await
            .map_err(|error| {
                format!(
                    "could not work out which threads are owed a reply in account {}: {error}",
                    account.id
                )
            })?;
        scope.threads.extend(ids);
        scope.live_messages.extend(
            state
                .store
                .list_message_ids_by_account(&account.id)
                .await
                .map_err(|error| error.to_string())?,
        );
    }
    Ok(scope)
}

async fn filter_to_cached_mail_accounts(
    state: &AppState,
    execution: &mut SearchExecution,
) -> Result<(), String> {
    let visible_accounts = state
        .store
        .list_cached_mail_accounts()
        .await
        .map_err(|e| e.to_string())?
        .into_iter()
        .map(|account| account.id.as_str())
        .collect::<HashSet<_>>();

    execution
        .results
        .retain(|result| visible_accounts.contains(&result.account_id));
    if let Some(explain) = execution.explain.as_mut() {
        let retained_ids = execution
            .results
            .iter()
            .map(|result| result.message_id.clone())
            .collect::<HashSet<_>>();
        explain
            .results
            .retain(|result| retained_ids.contains(&result.message_id.as_str()));
        for (index, result) in explain.results.iter_mut().enumerate() {
            result.rank = index as u32 + 1;
        }
        explain.final_results = execution.results.len() as u32;
    }
    if execution.results.is_empty() {
        execution.has_more = false;
        execution.next_offset = None;
    }
    Ok(())
}

async fn execute_search_ast(
    state: &AppState,
    ast: &QueryNode,
    options: &SearchExecutionOptions,
    owed: Option<&OwedReplyScope>,
) -> Result<SearchExecution, String> {
    let requested_window = options
        .limit
        .saturating_add(options.offset)
        .saturating_add(1);
    let lexical_window = if options.mode == SearchMode::Lexical {
        options.limit
    } else {
        requested_window.saturating_mul(4).max(100)
    };
    let lexical_page = lexical_search(
        state,
        ast,
        options.account_id.as_ref(),
        if options.mode == SearchMode::Lexical {
            options.limit
        } else {
            lexical_window
        },
        if options.mode == SearchMode::Lexical {
            options.offset
        } else {
            0
        },
        if options.mode == SearchMode::Lexical {
            options.sort.clone()
        } else {
            SortOrder::Relevance
        },
        owed,
    )
    .await?;
    let lexical_results = lexical_page.results.clone();

    if options.mode == SearchMode::Lexical {
        return Ok(build_execution(
            options.mode,
            SearchMode::Lexical,
            lexical_page.results,
            lexical_page.total,
            lexical_page.has_more,
            lexical_page.next_offset,
            ExecutionExplainInput {
                include_explain: options.explain,
                semantic_query: None,
                lexical_window,
                dense_window: None,
                lexical_results: &lexical_results,
                dense_results: &[],
                rrf_k: None,
                notes: Vec::new(),
            },
        ));
    }

    if !should_use_semantic(options.mode) {
        let page = paginate_results(lexical_results.clone(), options.offset, options.limit);
        return Ok(build_execution(
            options.mode,
            SearchMode::Lexical,
            page.results,
            page.total,
            page.has_more,
            page.next_offset,
            ExecutionExplainInput {
                include_explain: options.explain,
                semantic_query: None,
                lexical_window,
                dense_window: None,
                lexical_results: &lexical_results,
                dense_results: &[],
                rrf_k: None,
                notes: vec!["semantic search unavailable in this binary".to_string()],
            },
        ));
    }
    let semantic_enabled = state.config_snapshot().search.semantic.enabled;

    let Some(semantic_plan) = semantic_query_plan(ast) else {
        let mut notes = vec!["query has no semantic text terms; used lexical ranking".to_string()];
        if !semantic_enabled {
            notes.push("semantic search disabled in config".to_string());
        }
        let page = paginate_results(lexical_results.clone(), options.offset, options.limit);
        return Ok(build_execution(
            options.mode,
            SearchMode::Lexical,
            page.results,
            page.total,
            page.has_more,
            page.next_offset,
            ExecutionExplainInput {
                include_explain: options.explain,
                semantic_query: None,
                lexical_window,
                dense_window: None,
                lexical_results: &lexical_results,
                dense_results: &[],
                rrf_k: None,
                notes,
            },
        ));
    };
    let semantic_query = semantic_plan.text.clone();
    if semantic_query.is_empty() || has_negated_semantic_terms(ast) {
        let mut notes =
            vec!["query contains negated semantic terms; used lexical ranking".to_string()];
        if !semantic_enabled {
            notes.push("semantic search disabled in config".to_string());
        }
        let page = paginate_results(lexical_results.clone(), options.offset, options.limit);
        return Ok(build_execution(
            options.mode,
            SearchMode::Lexical,
            page.results,
            page.total,
            page.has_more,
            page.next_offset,
            ExecutionExplainInput {
                include_explain: options.explain,
                semantic_query: Some(semantic_query),
                lexical_window,
                dense_window: None,
                lexical_results: &lexical_results,
                dense_results: &[],
                rrf_k: None,
                notes,
            },
        ));
    }

    if !semantic_enabled {
        let page = paginate_results(lexical_results.clone(), options.offset, options.limit);
        return Ok(build_execution(
            options.mode,
            SearchMode::Lexical,
            page.results,
            page.total,
            page.has_more,
            page.next_offset,
            ExecutionExplainInput {
                include_explain: options.explain,
                semantic_query: Some(semantic_query),
                lexical_window,
                dense_window: None,
                lexical_results: &lexical_results,
                dense_results: &[],
                rrf_k: None,
                notes: vec!["semantic search disabled in config; used lexical ranking".to_string()],
            },
        ));
    }

    let dense_window = requested_window.saturating_mul(8).max(200);
    let semantic_hits = match state
        .semantic
        .search(&semantic_query, dense_window, &semantic_plan.source_kinds)
        .await
    {
        Ok(hits) => hits,
        Err(error) => {
            let page = paginate_results(lexical_results.clone(), options.offset, options.limit);
            return Ok(build_execution(
                options.mode,
                SearchMode::Lexical,
                page.results,
                page.total,
                page.has_more,
                page.next_offset,
                ExecutionExplainInput {
                    include_explain: options.explain,
                    semantic_query: Some(semantic_query),
                    lexical_window,
                    dense_window: Some(dense_window),
                    lexical_results: &lexical_results,
                    dense_results: &[],
                    rrf_k: None,
                    notes: vec![format!(
                        "semantic retrieval failed ({error}); used lexical ranking"
                    )],
                },
            ));
        }
    };

    let dense_results = filter_dense_hits(
        state,
        ast,
        options.account_id.as_ref(),
        semantic_hits,
        owed.map(|scope| &scope.threads),
    )
    .await?;
    if options.mode == SearchMode::Semantic {
        if dense_results.is_empty() {
            let page = paginate_results(lexical_results.clone(), options.offset, options.limit);
            return Ok(build_execution(
                options.mode,
                SearchMode::Lexical,
                page.results,
                page.total,
                page.has_more,
                page.next_offset,
                ExecutionExplainInput {
                    include_explain: options.explain,
                    semantic_query: Some(semantic_query),
                    lexical_window,
                    dense_window: Some(dense_window),
                    lexical_results: &lexical_results,
                    dense_results: &dense_results,
                    rrf_k: None,
                    notes: vec![
                        "semantic retrieval returned no dense candidates; fell back to lexical"
                            .into(),
                    ],
                },
            ));
        }
        let dense_results = sort_results(state, dense_results, options.sort.clone()).await?;
        let page = paginate_results(dense_results.clone(), options.offset, options.limit);
        return Ok(build_execution(
            options.mode,
            SearchMode::Semantic,
            page.results,
            page.total,
            page.has_more,
            page.next_offset,
            ExecutionExplainInput {
                include_explain: options.explain,
                semantic_query: Some(semantic_query),
                lexical_window,
                dense_window: Some(dense_window),
                lexical_results: &lexical_results,
                dense_results: &dense_results,
                rrf_k: None,
                notes: Vec::new(),
            },
        ));
    }

    let mut notes = Vec::new();
    if dense_results.is_empty() {
        notes.push(
            "dense retrieval returned no candidates; hybrid ranking used lexical results only"
                .to_string(),
        );
    }
    let fused_results = super::reciprocal_rank_fusion(&lexical_results, &dense_results, 60);
    let fused_results = sort_results(state, fused_results, options.sort.clone()).await?;
    let page = paginate_results(fused_results.clone(), options.offset, options.limit);
    Ok(build_execution(
        options.mode,
        SearchMode::Hybrid,
        page.results,
        page.total,
        page.has_more,
        page.next_offset,
        ExecutionExplainInput {
            include_explain: options.explain,
            semantic_query: Some(semantic_query),
            lexical_window,
            dense_window: Some(dense_window),
            lexical_results: &lexical_results,
            dense_results: &dense_results,
            rrf_k: Some(60),
            notes,
        },
    ))
}

pub(super) async fn lexical_search(
    state: &AppState,
    ast: &QueryNode,
    account_id: Option<&AccountId>,
    limit: usize,
    offset: usize,
    sort: SortOrder,
    owed: Option<&OwedReplyScope>,
) -> Result<SearchPage, String> {
    live_lexical_page(state, limit, offset, sort, |raw_limit, raw_offset, sort| {
        let tantivy_query = QueryBuilder::build_scoped(ast, account_id, owed);
        async move {
            state
                .search
                .search_ast(tantivy_query, raw_limit, raw_offset, sort)
                .await
                .map_err(|e| e.to_string())
        }
    })
    .await
}

async fn lexical_text_search(
    state: &AppState,
    query: &str,
    account_id: Option<&AccountId>,
    limit: usize,
    offset: usize,
    sort: SortOrder,
) -> Result<SearchPage, String> {
    live_lexical_page(
        state,
        limit,
        offset,
        sort,
        |raw_limit, raw_offset, sort| async move {
            let account_id = account_id.map(AccountId::as_str);
            state
                .search
                .search_in_account(query, account_id.as_deref(), raw_limit, raw_offset, sort)
                .await
                .map_err(|e| e.to_string())
        },
    )
    .await
}

async fn live_lexical_page<F, Fut>(
    state: &AppState,
    limit: usize,
    offset: usize,
    sort: SortOrder,
    mut fetch_raw_page: F,
) -> Result<SearchPage, String>
where
    F: FnMut(usize, usize, SortOrder) -> Fut,
    Fut: std::future::Future<Output = Result<SearchPage, String>>,
{
    if limit == 0 {
        return Ok(SearchPage {
            results: Vec::new(),
            total: 0,
            has_more: false,
            next_offset: None,
        });
    }

    let target_live = offset.saturating_add(limit).saturating_add(1);
    let mut raw_chunk = target_live.min(2_000);
    let mut raw_offset = 0usize;
    let mut live_results = Vec::new();
    let total = loop {
        let raw_page = fetch_raw_page(raw_chunk, raw_offset, sort.clone()).await?;
        let raw_len = raw_page.results.len();
        live_results.extend(filter_live_search_results(state, raw_page.results).await?);
        if !raw_page.has_more || raw_len == 0 {
            break live_results.len();
        }
        if live_results.len() >= target_live {
            break raw_page.total;
        }
        raw_offset = raw_offset.saturating_add(raw_len);
        raw_chunk = raw_chunk.max(200);
    };

    let has_more = live_results.len() > offset.saturating_add(limit);
    let results = live_results
        .into_iter()
        .skip(offset)
        .take(limit)
        .collect::<Vec<_>>();
    Ok(SearchPage {
        results,
        total,
        has_more,
        next_offset: has_more.then_some(offset.saturating_add(limit)),
    })
}

async fn filter_live_search_results(
    state: &AppState,
    results: Vec<SearchResult>,
) -> Result<Vec<SearchResult>, String> {
    if results.is_empty() {
        return Ok(results);
    }

    let message_ids = results
        .iter()
        .filter_map(parse_search_result_message_id)
        .collect::<Vec<_>>();
    let live_ids = state
        .store
        .cached_mail_ids(&message_ids)
        .await
        .map_err(|e| e.to_string())?;

    Ok(results
        .into_iter()
        .filter(|result| live_ids.contains(&result.message_id))
        .collect())
}

fn parse_search_result_message_id(result: &SearchResult) -> Option<MessageId> {
    Some(MessageId::from_uuid(
        uuid::Uuid::parse_str(&result.message_id).ok()?,
    ))
}

pub(super) async fn filter_dense_hits(
    state: &AppState,
    ast: &QueryNode,
    account_id: Option<&AccountId>,
    hits: Vec<SemanticHit>,
    owed_threads: Option<&HashSet<ThreadId>>,
) -> Result<Vec<SearchResult>, String> {
    if hits.is_empty() {
        return Ok(Vec::new());
    }

    let message_ids = hits
        .iter()
        .map(|hit| hit.message_id.clone())
        .collect::<Vec<_>>();
    let reply_later = if has_custom_filter(ast, |name| name == mxr_search::FILTER_REPLY_LATER) {
        state
            .store
            .reply_later_message_ids(&message_ids)
            .await
            .map_err(|error| error.to_string())?
    } else {
        HashSet::new()
    };
    let envelopes = state
        .store
        .list_envelopes_by_ids(&message_ids)
        .await
        .map_err(|e| e.to_string())?;
    let envelopes_by_id = envelopes
        .into_iter()
        .map(|envelope| (envelope.id.clone(), envelope))
        .collect::<HashMap<_, _>>();

    let mut results = Vec::new();
    for hit in hits {
        let Some(envelope) = envelopes_by_id.get(&hit.message_id) else {
            continue;
        };
        if account_id.is_some_and(|account_id| &envelope.account_id != account_id) {
            continue;
        }
        let replies = ReplyState {
            owed: owed_threads.is_some_and(|ids| ids.contains(&envelope.thread_id)),
            later: reply_later.contains(&envelope.id),
        };
        if !matches_structured_filters(ast, envelope, replies) {
            continue;
        }
        results.push(SearchResult {
            message_id: envelope.id.as_str(),
            account_id: envelope.account_id.as_str(),
            thread_id: envelope.thread_id.as_str(),
            score: hit.score,
        });
    }
    Ok(results)
}

#[cfg(test)]
mod owed_reply_filter_tests {
    use super::*;
    use crate::state::AppState;
    use mxr_core::types::{Address, Envelope, MessageDirection, MessageFlags, UnsubscribeMethod};
    use mxr_core::{AccountId, MessageId, ThreadId};
    use mxr_search::{SearchIndexEntry, SearchUpdateBatch};
    use std::sync::Arc;

    async fn index_envelope(state: &AppState, envelope: &Envelope) {
        state
            .search
            .apply_batch(SearchUpdateBatch {
                entries: vec![SearchIndexEntry {
                    envelope: envelope.clone(),
                    body: None,
                    reply_later: false,
                }],
                removed_message_ids: vec![],
            })
            .await
            .unwrap();
        state.search.commit().await.unwrap();
    }

    fn envelope_inbound(
        account_id: &AccountId,
        thread_id: &ThreadId,
        from_email: &str,
        days_ago: i64,
    ) -> Envelope {
        Envelope {
            id: MessageId::new(),
            account_id: account_id.clone(),
            provider_id: format!("p-{}", uuid::Uuid::now_v7()),
            thread_id: thread_id.clone(),
            message_id_header: Some(format!("<{}@example.com>", uuid::Uuid::now_v7())),
            in_reply_to: None,
            references: vec![],
            from: Address {
                name: Some("Alice".into()),
                email: from_email.into(),
            },
            to: vec![Address {
                name: None,
                email: "user@example.com".into(),
            }],
            cc: vec![],
            bcc: vec![],
            subject: "are we still on for friday?".into(),
            date: chrono::Utc::now() - chrono::Duration::days(days_ago),
            flags: MessageFlags::empty(),
            snippet: "are we still on".into(),
            has_attachments: false,
            size_bytes: 512,
            unsubscribe: UnsubscribeMethod::None,
            link_count: 0,
            body_word_count: 16,
            label_provider_ids: vec![],
            keywords: std::collections::BTreeSet::new(),
        }
    }

    #[tokio::test]
    async fn lexical_search_leaves_out_trash_and_spam_unless_the_query_asks() {
        let (state, _fake) = AppState::in_memory_with_fake().await.unwrap();
        let account_id = state.store.list_accounts().await.unwrap()[0].id.clone();
        let mut ids = Vec::new();
        for flags in [
            MessageFlags::empty(),
            MessageFlags::TRASH,
            MessageFlags::SPAM,
        ] {
            let envelope = Envelope {
                flags,
                subject: "quarterly invoice".into(),
                ..envelope_inbound(&account_id, &ThreadId::new(), "alice@example.com", 1)
            };
            state.store.upsert_envelope(&envelope).await.unwrap();
            index_envelope(&state, &envelope).await;
            ids.push(envelope.id.as_str());
        }
        let found = |query: &'static str| {
            let state = &state;
            async move {
                let mut found = execute_search(
                    state,
                    query,
                    10,
                    0,
                    None,
                    SearchMode::Lexical,
                    SortOrder::Relevance,
                    false,
                )
                .await
                .unwrap()
                .results
                .into_iter()
                .map(|result| result.message_id)
                .collect::<Vec<_>>();
                found.sort();
                found
            }
        };

        assert_eq!(found("invoice").await, vec![ids[0].clone()]);
        assert_eq!(found("in:trash invoice").await, vec![ids[1].clone()]);
        assert_eq!(found("in:spam invoice").await, vec![ids[2].clone()]);
        let mut all = ids.clone();
        all.sort();
        assert_eq!(found("in:anywhere invoice").await, all);
    }

    #[tokio::test]
    async fn a_search_selection_lifts_only_the_place_its_alternative_asks_for() {
        use mxr_protocol::{IpcMessage, IpcPayload, Request, Response, ResponseData};
        let (state, _fake) = AppState::in_memory_with_fake().await.unwrap();
        let state = Arc::new(state);
        let account_id = state.store.list_accounts().await.unwrap()[0].id.clone();
        let mut by_name = std::collections::HashMap::new();
        for (name, from, flags) in [
            ("alice inbox", "alice@example.com", MessageFlags::empty()),
            ("alice spam", "alice@example.com", MessageFlags::SPAM),
            ("bob trash", "bob@example.com", MessageFlags::TRASH),
            ("bob spam", "bob@example.com", MessageFlags::SPAM),
        ] {
            let envelope = Envelope {
                flags,
                subject: format!("{name} note"),
                ..envelope_inbound(&account_id, &ThreadId::new(), from, 1)
            };
            state.store.upsert_envelope(&envelope).await.unwrap();
            index_envelope(&state, &envelope).await;
            by_name.insert(envelope.id.as_str(), name);
        }
        let query = "in:trash OR from:alice@example.com".to_string();
        let request = |payload| IpcMessage {
            expected_workspace: None,
            id: 1,
            source: ::mxr_protocol::ClientKind::default(),
            payload: IpcPayload::Request(payload),
        };

        let selection = match crate::handler::handle_request(
            &state,
            &request(Request::Search {
                limit_from_config: false,
                query: query.clone(),
                limit: mxr_protocol::SEARCH_HARD_CAP,
                offset: 0,
                account_id: None,
                mode: None,
                sort: Some(SortOrder::DateDesc),
                explain: false,
            }),
        )
        .await
        .payload
        {
            IpcPayload::Response(Response::Ok {
                data: ResponseData::SearchResults { results, .. },
            }) => results,
            other => panic!("expected search results, got {other:?}"),
        };
        let mut selected = selection
            .iter()
            .map(|result| by_name[&result.message_id.as_str()])
            .collect::<Vec<_>>();
        selected.sort_unstable();
        assert_eq!(selected, vec!["alice inbox", "bob trash"]);

        let count = match crate::handler::handle_request(
            &state,
            &request(Request::Count {
                query,
                account_id: None,
                mode: None,
            }),
        )
        .await
        .payload
        {
            IpcPayload::Response(Response::Ok {
                data: ResponseData::Count { count },
            }) => count,
            other => panic!("expected a count, got {other:?}"),
        };
        assert_eq!(count as usize, selection.len());
    }

    #[tokio::test]
    async fn is_owed_reply_search_matches_list_owed_replies() {
        let (state, _fake) = AppState::in_memory_with_fake().await.unwrap();
        let state = Arc::new(state);
        let account_id = state.store.list_accounts().await.unwrap()[0].id.clone();

        let thread_id = ThreadId::new();
        let envelope = envelope_inbound(&account_id, &thread_id, "alice@example.com", 10);
        state
            .store
            .upsert_envelope_with_direction(&envelope, MessageDirection::Inbound)
            .await
            .unwrap();
        index_envelope(&state, &envelope).await;
        state.store.refresh_contacts().await.unwrap();

        let listed: Vec<_> = state
            .store
            .list_owed_replies(&account_id, None, None, 100)
            .await
            .unwrap()
            .into_iter()
            .map(|r| r.thread_id.as_str().clone())
            .collect();
        assert!(
            listed.contains(&thread_id.as_str().clone()),
            "test setup: list_owed_replies should include the seeded thread, got {listed:?}"
        );

        let execution = execute_search(
            &state,
            "is:owed-reply",
            100,
            0,
            None,
            SearchMode::Lexical,
            SortOrder::DateDesc,
            false,
        )
        .await
        .unwrap();
        let searched_threads: Vec<_> = execution
            .results
            .iter()
            .map(|r| r.thread_id.clone())
            .collect();
        assert!(
            searched_threads.contains(&thread_id.as_str().clone()),
            "is:owed-reply search must include the same thread; got {searched_threads:?}"
        );
    }

    async fn seed_owed_and_answered(
        state: &AppState,
        account_id: &AccountId,
        owed: usize,
        answered: usize,
    ) -> HashSet<String> {
        let mut owed_threads = HashSet::new();
        for i in 0..owed {
            let thread_id = ThreadId::new();
            let envelope =
                envelope_inbound(account_id, &thread_id, "alice@example.com", 3 + i as i64);
            state
                .store
                .upsert_envelope_with_direction(&envelope, MessageDirection::Inbound)
                .await
                .unwrap();
            index_envelope(state, &envelope).await;
            owed_threads.insert(thread_id.as_str().clone());
        }
        let now = chrono::Utc::now();
        for i in 0..answered {
            let thread_id = ThreadId::new();
            let mut inbound = envelope_inbound(account_id, &thread_id, "bob@example.com", 0);
            inbound.date = now - chrono::Duration::hours(2) - chrono::Duration::minutes(i as i64);
            state
                .store
                .upsert_envelope_with_direction(&inbound, MessageDirection::Inbound)
                .await
                .unwrap();
            index_envelope(state, &inbound).await;

            let mut reply = envelope_inbound(account_id, &thread_id, "user@example.com", 0);
            reply.from = Address {
                name: None,
                email: "user@example.com".into(),
            };
            reply.to = vec![Address {
                name: None,
                email: "bob@example.com".into(),
            }];
            reply.date = now - chrono::Duration::minutes(i as i64);
            state
                .store
                .upsert_envelope_with_direction(&reply, MessageDirection::Outbound)
                .await
                .unwrap();
            index_envelope(state, &reply).await;
        }
        state.store.refresh_contacts().await.unwrap();
        owed_threads
    }

    async fn owed_page(state: &AppState, limit: usize, offset: usize) -> SearchExecution {
        execute_search(
            state,
            "is:owed-reply",
            limit,
            offset,
            None,
            SearchMode::Lexical,
            SortOrder::DateDesc,
            false,
        )
        .await
        .unwrap()
    }

    #[tokio::test]
    async fn owed_count_excludes_a_stale_hit_beyond_the_first_page() {
        let (state, _fake) = AppState::in_memory_with_fake().await.unwrap();
        let account = state.store.list_accounts().await.unwrap()[0].id.clone();
        let owed = seed_owed_and_answered(&state, &account, 3, 0).await;
        let thread = owed.iter().next().unwrap().parse().unwrap();
        let stale = envelope_inbound(&account, &thread, "former@example.com", 30);
        index_envelope(&state, &stale).await;

        let first = owed_page(&state, 1, 0).await;
        let all = owed_page(&state, 100, 0).await;
        let selected = super::super::search_resolve::resolve_search_selection(
            &state,
            "is:owed",
            Some(&account),
        )
        .await
        .unwrap();
        assert_eq!(selected.ids.len(), 3);
        assert_eq!(all.total, selected.ids.len());
        assert_eq!(first.total, all.total);
        assert_eq!(first.results.len(), 1);
        assert_eq!(first.next_offset, Some(1));
    }

    #[tokio::test]
    async fn lexical_owed_pages_continue_without_gaps_or_repeats() {
        let (state, _fake) = AppState::in_memory_with_fake().await.unwrap();
        let account_id = state.store.list_accounts().await.unwrap()[0].id.clone();
        let owed = seed_owed_and_answered(&state, &account_id, 7, 30).await;

        let everything: Vec<String> = owed_page(&state, 100, 0)
            .await
            .results
            .into_iter()
            .map(|r| r.message_id)
            .collect();
        assert_eq!(everything.len(), 7);

        let mut paged = Vec::new();
        let mut offset = 0;
        loop {
            let page = owed_page(&state, 3, offset).await;
            assert_eq!(page.total, owed.len());
            assert!(page.results.iter().all(|r| owed.contains(&r.thread_id)));
            paged.extend(page.results.iter().map(|r| r.message_id.clone()));
            let remaining = 7 - paged.len();
            assert_eq!(
                page.has_more,
                remaining > 0,
                "has_more must be false only once nothing remains (remaining {remaining})"
            );
            match page.next_offset {
                Some(next) => {
                    assert_eq!(page.results.len(), 3, "a page with more to come is full");
                    offset = next;
                }
                None => break,
            }
            assert!(paged.len() <= 7, "paging ran past the owed set");
        }
        assert_eq!(paged, everything);
        assert_eq!(owed.len(), 7);
    }

    #[tokio::test]
    async fn no_owed_threads_still_allows_matches_in_other_branches() {
        let (state, _fake) = AppState::in_memory_with_fake().await.unwrap();
        let account = state.store.list_accounts().await.unwrap()[0].id.clone();
        seed_owed_and_answered(&state, &account, 0, 1).await;

        for (query, expected) in [
            ("is:owed-reply", 0),
            ("-is:owed", 2),
            ("is:owed OR from:bob@example.com", 1),
        ] {
            let page = execute_search(
                &state,
                query,
                10,
                0,
                Some(&account),
                SearchMode::Lexical,
                SortOrder::DateDesc,
                false,
            )
            .await
            .unwrap();
            assert_eq!(page.results.len(), expected, "{query}");
            assert_eq!(page.total, expected, "{query}");
        }
    }

    #[tokio::test]
    async fn semantic_candidates_respect_reply_later_and_keyword_filters() {
        let (state, _fake) = AppState::in_memory_with_fake().await.unwrap();
        let account = state.store.list_accounts().await.unwrap()[0].id.clone();
        let mut flagged = envelope_inbound(&account, &ThreadId::new(), "a@example.com", 2);
        let other = envelope_inbound(&account, &ThreadId::new(), "b@example.com", 1);
        flagged.keywords.insert("$Project".into());
        for envelope in [&flagged, &other] {
            state
                .store
                .upsert_envelope_with_direction(envelope, MessageDirection::Inbound)
                .await
                .unwrap();
        }
        state
            .store
            .set_message_keywords(&flagged.id, &flagged.keywords)
            .await
            .unwrap();
        state
            .store
            .set_reply_later(&flagged.id, chrono::Utc::now())
            .await
            .unwrap();

        for (query, expected) in [
            ("design is:reply-later", &flagged.id),
            ("design -is:reply-later", &other.id),
            ("design is:$project", &flagged.id),
            ("design -is:$project", &other.id),
        ] {
            let hits = [&flagged, &other]
                .map(|envelope| SemanticHit {
                    message_id: envelope.id.clone(),
                    score: 1.0,
                    chunk_id: mxr_core::SemanticChunkId::new(),
                    source_kind: mxr_core::SemanticChunkSourceKind::Body,
                    snippet: "design".into(),
                })
                .into();
            let accepted = filter_dense_hits(
                &state,
                &parse_query(query).unwrap(),
                Some(&account),
                hits,
                None,
            )
            .await
            .unwrap();
            assert_eq!(accepted.len(), 1, "{query}");
            assert_eq!(accepted[0].message_id, expected.as_str(), "{query}");
        }
    }

    #[test]
    fn semantic_filters_respect_the_position_of_owed_in_the_query() {
        let from_bob = envelope_inbound(&AccountId::new(), &ThreadId::new(), "bob@example.com", 1);
        for (query, owed, expected) in [
            ("is:owed", false, false),
            ("is:owed-reply", true, true),
            ("-is:owed-reply", true, false),
            ("is:owed OR from:bob@example.com", false, true),
            ("is:owed OR from:alice@example.com", false, false),
            ("is:owed from:alice@example.com", true, false),
        ] {
            let ast = parse_query(query).unwrap();
            assert_eq!(
                matches_structured_filters(&ast, &from_bob, ReplyState { owed, later: false }),
                expected,
                "{query}"
            );
        }
    }

    #[tokio::test]
    async fn owed_search_count_and_selection_apply_the_same_boolean_query() {
        let (state, _fake) = AppState::in_memory_with_fake().await.unwrap();
        let account = state.store.list_accounts().await.unwrap()[0].id.clone();
        seed_owed_and_answered(&state, &account, 7, 30).await;

        for (query, expected) in [
            ("is:owed-reply", 7),
            ("-is:owed-reply", 60),
            ("is:owed-reply OR from:bob@example.com", 37),
            ("is:owed from:alice@example.com", 7),
            ("is:owed from:bob@example.com", 0),
        ] {
            let search = execute_search(
                &state,
                query,
                100,
                0,
                Some(&account),
                SearchMode::Lexical,
                SortOrder::DateDesc,
                false,
            )
            .await
            .unwrap();
            let selected = super::super::search_resolve::resolve_search_selection(
                &state,
                query,
                Some(&account),
            )
            .await
            .unwrap();
            let count = super::super::count(&state, query, Some(&account), SearchMode::Lexical)
                .await
                .unwrap();
            assert_eq!(search.results.len(), expected, "{query}");
            assert_eq!(search.total, expected, "{query}");
            assert!(
                matches!(count, mxr_protocol::ResponseData::Count { count } if count as usize == expected),
                "{query}"
            );
            assert_eq!(
                selected
                    .ids
                    .iter()
                    .map(MessageId::as_str)
                    .collect::<HashSet<_>>(),
                search
                    .results
                    .into_iter()
                    .map(|hit| hit.message_id)
                    .collect(),
                "{query}"
            );
        }
    }

    #[tokio::test]
    async fn label_search_by_display_name_resolves_to_provider_id() {
        use mxr_core::types::{Label, LabelKind};
        use mxr_core::LabelId;

        let (state, _fake) = AppState::in_memory_with_fake().await.unwrap();
        let state = Arc::new(state);
        let account_id = state.store.list_accounts().await.unwrap()[0].id.clone();

        let label = Label {
            id: LabelId::new(),
            account_id: account_id.clone(),
            name: "Notto".into(),
            kind: LabelKind::User,
            color: None,
            provider_id: "Label_101".into(),
            unread_count: 0,
            total_count: 1,
            role: None,
        };
        state.store.upsert_label(&label).await.unwrap();

        let thread_id = ThreadId::new();
        let mut envelope = envelope_inbound(&account_id, &thread_id, "alice@example.com", 1);
        envelope.label_provider_ids = vec!["Label_101".into()];
        state.store.upsert_envelope(&envelope).await.unwrap();
        index_envelope(&state, &envelope).await;

        let execution = execute_search(
            &state,
            "label:Notto",
            100,
            0,
            None,
            SearchMode::Lexical,
            SortOrder::DateDesc,
            false,
        )
        .await
        .unwrap();
        let hit_ids: Vec<_> = execution
            .results
            .iter()
            .map(|r| r.message_id.clone())
            .collect();
        assert!(
            hit_ids.contains(&envelope.id.as_str()),
            "label:Notto should resolve to Label_101 and match the indexed envelope; got {hit_ids:?}"
        );
    }

    #[tokio::test]
    async fn lexical_search_skips_stale_index_rows_before_pagination() {
        let (state, _fake) = AppState::in_memory_with_fake().await.unwrap();
        let state = Arc::new(state);
        let account_id = state.store.list_accounts().await.unwrap()[0].id.clone();

        let base_time = chrono::Utc::now();
        for i in 0..10 {
            let thread_id = ThreadId::new();
            let mut stale = envelope_inbound(&account_id, &thread_id, "stale@example.com", 0);
            stale.subject = format!("triage survey stale {i}");
            stale.date = base_time - chrono::Duration::seconds(i);
            index_envelope(&state, &stale).await;
        }

        let mut live_ids = Vec::new();
        for i in 0..25 {
            let thread_id = ThreadId::new();
            let mut envelope = envelope_inbound(&account_id, &thread_id, "live@example.com", 1);
            envelope.subject = format!("triage survey live {i}");
            envelope.date = base_time - chrono::Duration::hours(1) - chrono::Duration::seconds(i);
            state.store.upsert_envelope(&envelope).await.unwrap();
            index_envelope(&state, &envelope).await;
            live_ids.push(envelope.id.as_str());
        }

        let execution = execute_search(
            &state,
            "triage",
            25,
            0,
            None,
            SearchMode::Lexical,
            SortOrder::DateDesc,
            false,
        )
        .await
        .unwrap();
        let returned_ids = execution
            .results
            .iter()
            .map(|result| result.message_id.clone())
            .collect::<Vec<_>>();

        assert_eq!(returned_ids.len(), 25);
        assert_eq!(returned_ids, live_ids);
        assert_eq!(execution.total, 25);
        assert!(!execution.has_more);
    }

    #[tokio::test]
    async fn account_scoped_search_filters_before_pagination() {
        let (state, _fake) = AppState::in_memory_with_fake().await.unwrap();
        let state = Arc::new(state);
        let default_account_id = state.store.list_accounts().await.unwrap()[0].id.clone();
        let other_account_id = AccountId::new();
        let other_account = crate::test_fixtures::test_account_with_id(other_account_id.clone());
        state.store.insert_account(&other_account).await.unwrap();

        let default_thread = ThreadId::new();
        let default_envelope = envelope_inbound(
            &default_account_id,
            &default_thread,
            "alice@example.com",
            10,
        );
        state
            .store
            .upsert_envelope(&default_envelope)
            .await
            .unwrap();
        index_envelope(&state, &default_envelope).await;

        let other_thread = ThreadId::new();
        let other_envelope =
            envelope_inbound(&other_account_id, &other_thread, "alice@example.com", 0);
        state.store.upsert_envelope(&other_envelope).await.unwrap();
        index_envelope(&state, &other_envelope).await;

        let scoped = execute_search(
            &state,
            "friday",
            1,
            0,
            Some(&default_account_id),
            SearchMode::Lexical,
            SortOrder::DateDesc,
            true,
        )
        .await
        .unwrap();

        assert_eq!(scoped.results.len(), 1);
        assert_eq!(scoped.results[0].message_id, default_envelope.id.as_str());
        let explain = scoped.explain.as_ref().unwrap();
        assert_eq!(explain.final_results, 1);
        assert_eq!(explain.results.len(), 1);
        assert_eq!(
            explain.results[0].message_id.as_str(),
            default_envelope.id.as_str()
        );
    }
}

#[cfg(all(test, feature = "semantic-local"))]
mod tests {
    use super::*;
    use crate::state::AppState;
    use crate::test_fixtures::TestEnvelopeBuilder;
    use mxr_core::types::{AttachmentDisposition, AttachmentMeta, MessageBody, MessageMetadata};
    use std::sync::Arc;
    use tempfile::tempdir;

    fn keyword_embedder(
        _profile: mxr_core::SemanticProfile,
        texts: &[String],
    ) -> anyhow::Result<Vec<Vec<f32>>> {
        Ok(texts
            .iter()
            .map(|text| {
                let contains = |needle: &str| text.contains(needle) as u8 as f32;
                vec![
                    contains("deployment"),
                    contains("roadmap"),
                    contains("attachment"),
                    contains("notes"),
                    1.0,
                ]
            })
            .collect())
    }

    fn text_body(
        message_id: &mxr_core::MessageId,
        text_plain: &str,
        attachments: Vec<AttachmentMeta>,
    ) -> MessageBody {
        MessageBody {
            message_id: message_id.clone(),
            text_plain: Some(text_plain.into()),
            text_html: None,
            attachments,
            fetched_at: chrono::Utc::now(),
            metadata: MessageMetadata::default(),
        }
    }

    fn assert_dense_retrieval_ran(execution: &SearchExecution) {
        let explain = execution
            .explain
            .as_ref()
            .expect("the execution was asked for an explain");
        assert_eq!(explain.executed_mode, SearchMode::Hybrid);
        assert!(
            explain.dense_window.is_some(),
            "dense retrieval never ran: {explain:?}"
        );
        assert!(
            explain.dense_candidates >= 1,
            "no dense candidates were fused in: {explain:?}"
        );
        assert!(
            explain.notes.is_empty(),
            "hybrid ranking fell back: {:?}",
            explain.notes
        );
    }

    async fn index_for_lexical_search(
        state: &AppState,
        envelope: &mxr_core::types::Envelope,
        body: Option<&MessageBody>,
    ) {
        state
            .search
            .apply_batch(mxr_search::SearchUpdateBatch {
                entries: vec![mxr_search::SearchIndexEntry {
                    envelope: envelope.clone(),
                    body: body.cloned(),
                    reply_later: false,
                }],
                removed_message_ids: Vec::new(),
            })
            .await
            .unwrap();
        state.search.commit().await.unwrap();
    }

    fn multi_chunk_text(lead: &str) -> String {
        let filler = "The rollout runbook lists the staging checks, the owner on \
                      call and the rollback plan for every service in the fleet. ";
        format!("{lead} {}", filler.repeat(12))
    }

    async fn enable_semantic_for_test(state: &AppState) {
        let mut config = state.config_snapshot();
        config.search.semantic.enabled = true;
        state.set_config_for_test(config).await;
        state
            .semantic
            .set_test_embedder(keyword_embedder)
            .await
            .unwrap();
        state
            .semantic
            .use_profile(mxr_core::SemanticProfile::BgeSmallEnV15)
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn execute_search_uses_dense_source_kinds_for_fielded_queries() {
        let state = Arc::new(AppState::in_memory().await.unwrap());
        let account_id = state.default_account_id();
        let attachment_dir = tempdir().unwrap();
        let attachment_path = attachment_dir.path().join("deployment-notes.txt");
        std::fs::write(
            &attachment_path,
            multi_chunk_text("Attachment deployment notes."),
        )
        .unwrap();

        let subject_message = TestEnvelopeBuilder::new()
            .account_id(account_id.clone())
            .provider_id("semantic-subject")
            .subject("Deployment update")
            .snippet("header match")
            .build();
        let body_message = TestEnvelopeBuilder::new()
            .account_id(account_id.clone())
            .provider_id("semantic-body")
            .subject("Weekly update")
            .snippet("body match")
            .build();
        let attachment_message = TestEnvelopeBuilder::new()
            .account_id(account_id)
            .provider_id("semantic-attachment")
            .subject("Weekly update")
            .snippet("attachment match")
            .has_attachments(true)
            .build();

        let bodies = [
            (
                &body_message,
                text_body(
                    &body_message.id,
                    &multi_chunk_text("Deployment checklist notes live in the message body."),
                    Vec::new(),
                ),
            ),
            (
                &attachment_message,
                text_body(
                    &attachment_message.id,
                    "",
                    vec![AttachmentMeta {
                        id: mxr_core::AttachmentId::new(),
                        message_id: attachment_message.id.clone(),
                        filename: "deployment-notes.txt".into(),
                        mime_type: "text/plain".into(),
                        disposition: AttachmentDisposition::Attachment,
                        content_id: None,
                        content_location: None,
                        size_bytes: std::fs::metadata(&attachment_path).unwrap().len(),
                        local_path: Some(attachment_path.clone()),
                        provider_id: "att-1".into(),
                    }],
                ),
            ),
        ];
        state.store.upsert_envelope(&subject_message).await.unwrap();
        for (envelope, body) in &bodies {
            state.store.upsert_envelope(envelope).await.unwrap();
            state.store.insert_body(body).await.unwrap();
        }
        index_for_lexical_search(&state, &subject_message, None).await;
        for (envelope, body) in &bodies {
            index_for_lexical_search(&state, envelope, Some(body)).await;
        }

        enable_semantic_for_test(&state).await;

        let subject_execution = execute_search(
            &state,
            "subject:deployment",
            1,
            0,
            None,
            SearchMode::Hybrid,
            SortOrder::Relevance,
            true,
        )
        .await
        .unwrap();
        assert_eq!(subject_execution.executed_mode, SearchMode::Hybrid);
        assert_eq!(subject_execution.results.len(), 1);
        assert_eq!(
            subject_execution.results[0].message_id,
            subject_message.id.as_str()
        );
        assert_eq!(
            subject_execution
                .explain
                .as_ref()
                .and_then(|explain| explain.semantic_query.as_deref()),
            Some("deployment")
        );
        assert_dense_retrieval_ran(&subject_execution);

        let body_execution = execute_search(
            &state,
            "body:deployment",
            1,
            0,
            None,
            SearchMode::Hybrid,
            SortOrder::Relevance,
            true,
        )
        .await
        .unwrap();
        assert_eq!(body_execution.executed_mode, SearchMode::Hybrid);
        assert_eq!(body_execution.results.len(), 1);
        assert_eq!(
            body_execution.results[0].message_id,
            body_message.id.as_str()
        );
        assert_dense_retrieval_ran(&body_execution);
        assert_eq!(
            body_execution
                .explain
                .as_ref()
                .map(|explain| explain.dense_candidates),
            Some(1),
            "body: must retrieve only the message that has body chunks"
        );

        let filename_execution = execute_search(
            &state,
            "filename:deployment",
            1,
            0,
            None,
            SearchMode::Hybrid,
            SortOrder::Relevance,
            true,
        )
        .await
        .unwrap();
        assert_eq!(filename_execution.executed_mode, SearchMode::Hybrid);
        assert_eq!(filename_execution.results.len(), 1);
        assert_eq!(
            filename_execution.results[0].message_id,
            attachment_message.id.as_str()
        );
        assert_dense_retrieval_ran(&filename_execution);
        assert_eq!(
            filename_execution
                .explain
                .as_ref()
                .map(|explain| explain.dense_candidates),
            Some(1),
            "filename: must retrieve only the message that has attachment chunks"
        );
    }

    #[tokio::test]
    async fn execute_search_hybrid_falls_back_to_lexical_when_semantic_is_disabled() {
        let state = Arc::new(AppState::in_memory().await.unwrap());
        let mut config = state.config_snapshot();
        config.search.semantic.enabled = false;
        state.set_config_for_test(config).await;

        let account_id = state.default_account_id();
        let message = crate::test_fixtures::TestEnvelopeBuilder::new()
            .account_id(account_id)
            .provider_id("lexical-body")
            .subject("Weekly update")
            .snippet("body match")
            .build();

        state.store.upsert_envelope(&message).await.unwrap();
        let body = text_body(
            &message.id,
            "Deployment checklist lives in the message body",
            Vec::new(),
        );
        state.store.insert_body(&body).await.unwrap();
        state
            .search
            .apply_batch(mxr_search::SearchUpdateBatch {
                entries: vec![mxr_search::SearchIndexEntry {
                    envelope: message.clone(),
                    body: Some(body.clone()),
                    reply_later: false,
                }],
                removed_message_ids: Vec::new(),
            })
            .await
            .unwrap();

        let execution = execute_search(
            &state,
            "body:deployment",
            10,
            0,
            None,
            SearchMode::Hybrid,
            SortOrder::Relevance,
            true,
        )
        .await
        .unwrap();

        assert_eq!(execution.executed_mode, SearchMode::Lexical);
        assert_eq!(execution.results.len(), 1);
        assert_eq!(execution.results[0].message_id, message.id.as_str());
        assert!(execution
            .explain
            .as_ref()
            .unwrap()
            .notes
            .iter()
            .any(|note| note.contains("semantic search disabled in config")));
    }
}
