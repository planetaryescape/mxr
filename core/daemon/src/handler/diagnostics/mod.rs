mod label_resolve;
mod search_execute;
mod search_fallback;
mod search_filter;
pub(crate) mod search_resolve;

use search_execute::{execute_search, execute_search_or_fallback};

use super::status_helpers::{
    build_account_sync_status, collect_doctor_report, collect_status_snapshot,
    feature_health_report, search_worker_failed, StatusSnapshotFields,
};
use super::{
    handle_export_search, handle_export_thread, helpers::protocol_event_entry, HandlerResult,
};
use crate::state::owned_addresses_after_change;
use crate::state::AppState;
use mxr_core::id::{AccountId, MessageId, ThreadId};
use mxr_core::types::{
    Envelope, ExportFormat, MessageFlags, SearchMode, SemanticProfile, SortOrder,
};
use mxr_protocol::IPC_PROTOCOL_VERSION;
use mxr_protocol::{
    DaemonEvent, LlmConfigData, LlmOverrideData, LlmOverridesData, ResponseData,
    SearchAggregationGroupBy, SearchAggregationRow, SearchDegraded, SearchExplain,
    SearchExplainResult, SearchResultItem,
};
use mxr_search::{SearchPage, SearchResult};
use mxr_store::{AccountDirectionChanges, SyncRuntimeStatusUpdate, PRIMARY_REMOVAL_REFUSED};
use std::collections::HashMap;

#[cfg(not(test))]
const MANUAL_SYNC_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10 * 60);
#[cfg(test)]
const MANUAL_SYNC_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

#[derive(Debug)]
struct SearchExecution {
    results: Vec<SearchResult>,
    total: usize,
    has_more: bool,
    next_offset: Option<usize>,
    executed_mode: SearchMode,
    explain: Option<SearchExplain>,
    degraded: Option<SearchDegraded>,
}

struct ExecutionExplainInput<'a> {
    include_explain: bool,
    semantic_query: Option<String>,
    lexical_window: usize,
    dense_window: Option<usize>,
    lexical_results: &'a [SearchResult],
    dense_results: &'a [SearchResult],
    rrf_k: Option<usize>,
    notes: Vec<String>,
}

pub(crate) async fn list_events(
    state: &AppState,
    filter: mxr_store::EventLogFilter<'_>,
) -> HandlerResult {
    let entries = state.store.list_events_filtered(filter).await?;
    Ok(ResponseData::EventLogEntries {
        entries: entries.into_iter().map(protocol_event_entry).collect(),
    })
}

pub(crate) async fn get_logs(
    state: &AppState,
    limit: u32,
    level: Option<&str>,
    search: Option<&str>,
) -> HandlerResult {
    let lines =
        super::helpers::recent_log_lines_filtered(state, limit as usize, level, search).await?;
    Ok(ResponseData::LogLines { lines })
}

pub(crate) async fn doctor_report(state: &AppState) -> HandlerResult {
    let report = collect_doctor_report(state).await?;
    Ok(ResponseData::DoctorReport { report })
}

pub(crate) async fn bug_report(
    verbose: bool,
    full_logs: bool,
    since: Option<String>,
) -> HandlerResult {
    let content =
        crate::bug_report::generate_report_markdown(&crate::bug_report::BugReportOptions {
            edit: false,
            stdout: false,
            clipboard: false,
            github: false,
            output: None,
            verbose,
            full_logs,
            no_sanitize: false,
            since,
        })
        .await
        .map_err(|e| e.to_string())?;
    Ok(ResponseData::BugReport { content })
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn search(
    state: &AppState,
    query: &str,
    limit: u32,
    offset: u32,
    account_id: Option<&AccountId>,
    mode: SearchMode,
    sort: SortOrder,
    explain: bool,
) -> HandlerResult {
    let execution = execute_search_or_fallback(
        state,
        query,
        limit as usize,
        offset as usize,
        account_id,
        mode,
        sort,
        explain,
    )
    .await?;
    Ok(ResponseData::SearchResults {
        results: search_result_items(execution.results, execution.executed_mode),
        total: execution.total as u32,
        has_more: execution.has_more,
        next_offset: execution.next_offset.map(|value| value as u32),
        explain: execution.explain,
        limit: Some(limit),
        degraded: execution.degraded,
    })
}

pub(crate) async fn count(
    state: &AppState,
    query: &str,
    account_id: Option<&AccountId>,
    mode: SearchMode,
) -> HandlerResult {
    let results = execute_search(
        state,
        query,
        1,
        0,
        account_id,
        mode,
        SortOrder::DateDesc,
        false,
    )
    .await;
    Ok(ResponseData::Count {
        count: results?.total as u32,
    })
}

pub(crate) async fn search_aggregation(
    state: &AppState,
    query: &str,
    account_id: Option<&AccountId>,
    mode: SearchMode,
    group_by: SearchAggregationGroupBy,
    limit: Option<u32>,
) -> HandlerResult {
    let first_page = execute_search(
        state,
        query,
        1,
        0,
        account_id,
        mode,
        SortOrder::DateDesc,
        false,
    )
    .await?;
    if first_page.total == 0 {
        return Ok(ResponseData::SearchAggregation {
            query: query.to_string(),
            group_by,
            total: 0,
            groups: Vec::new(),
        });
    }

    let execution = execute_search(
        state,
        query,
        first_page.total,
        0,
        account_id,
        mode,
        SortOrder::DateDesc,
        false,
    )
    .await?;
    let message_ids = execution
        .results
        .iter()
        .filter_map(|result| result.message_id.parse().ok())
        .collect::<Vec<MessageId>>();
    let envelopes = state
        .store
        .list_envelopes_by_ids(&message_ids)
        .await?
        .into_iter()
        .map(|envelope| (envelope.id.clone(), envelope))
        .collect::<HashMap<_, _>>();

    let mut buckets: HashMap<String, AggregationBucket> = HashMap::new();
    for message_id in message_ids {
        let Some(envelope) = envelopes.get(&message_id) else {
            continue;
        };
        for (key, label) in group_keys_for_envelope(state, group_by, envelope).await? {
            let bucket = buckets
                .entry(key.clone())
                .or_insert_with(|| AggregationBucket {
                    key,
                    label,
                    count: 0,
                    unread: 0,
                    oldest: None,
                    newest: None,
                });
            bucket.count += 1;
            if !envelope.flags.contains(MessageFlags::READ) {
                bucket.unread += 1;
            }
            let ts = envelope.date.timestamp();
            bucket.oldest = Some(bucket.oldest.map_or(ts, |oldest| oldest.min(ts)));
            bucket.newest = Some(bucket.newest.map_or(ts, |newest| newest.max(ts)));
        }
    }

    let mut groups = buckets
        .into_values()
        .map(AggregationBucket::into_row)
        .collect::<Vec<_>>();
    groups.sort_by(|a, b| {
        b.count
            .cmp(&a.count)
            .then_with(|| b.unread.cmp(&a.unread))
            .then_with(|| b.newest.cmp(&a.newest))
            .then_with(|| a.label.cmp(&b.label))
    });
    if let Some(limit) = limit {
        groups.truncate(limit as usize);
    }

    Ok(ResponseData::SearchAggregation {
        query: query.to_string(),
        group_by,
        total: execution.total as u32,
        groups,
    })
}

struct AggregationBucket {
    key: String,
    label: String,
    count: u32,
    unread: u32,
    oldest: Option<i64>,
    newest: Option<i64>,
}

impl AggregationBucket {
    fn into_row(self) -> SearchAggregationRow {
        SearchAggregationRow {
            key: self.key,
            label: self.label,
            count: self.count,
            unread: self.unread,
            oldest: self.oldest,
            newest: self.newest,
        }
    }
}

async fn group_keys_for_envelope(
    state: &AppState,
    group_by: SearchAggregationGroupBy,
    envelope: &Envelope,
) -> Result<Vec<(String, String)>, sqlx::Error> {
    let groups = match group_by {
        SearchAggregationGroupBy::From => {
            let key = envelope.from.email.trim().to_ascii_lowercase();
            if key.is_empty() {
                vec![("(unknown)".into(), "(unknown)".into())]
            } else {
                let label = envelope
                    .from
                    .name
                    .as_deref()
                    .filter(|name| !name.trim().is_empty())
                    .map_or_else(|| key.clone(), |name| format!("{} <{}>", name.trim(), key));
                vec![(key, label)]
            }
        }
        SearchAggregationGroupBy::Category => {
            let mut categories = envelope
                .label_provider_ids
                .iter()
                .filter_map(|label| category_from_label(label))
                .map(|category| (category.clone(), category))
                .collect::<Vec<_>>();
            if categories.is_empty() {
                categories.push(("(none)".into(), "(none)".into()));
            }
            categories
        }
        SearchAggregationGroupBy::List => match state.store.get_body(&envelope.id).await? {
            Some(body) => match body.metadata.list_id {
                Some(list) => {
                    let normalized = list.trim().to_ascii_lowercase();
                    if normalized.is_empty() {
                        vec![("(none)".into(), "(none)".into())]
                    } else {
                        vec![(normalized.clone(), normalized)]
                    }
                }
                None => vec![("(none)".into(), "(none)".into())],
            },
            None => vec![("(none)".into(), "(none)".into())],
        },
    };
    Ok(groups)
}

fn category_from_label(label: &str) -> Option<String> {
    let label = label.trim();
    let category = label
        .strip_prefix("CATEGORY_")
        .or_else(|| label.strip_prefix("category:"))?;
    let category = category.trim().to_ascii_lowercase();
    (!category.is_empty()).then_some(category)
}

pub(crate) async fn count_search_matches(
    state: &AppState,
    query: &str,
    account_id: Option<&AccountId>,
    mode: SearchMode,
) -> Result<u32, String> {
    let execution = execute_search(
        state,
        query,
        10_000,
        0,
        account_id,
        mode,
        SortOrder::DateDesc,
        false,
    )
    .await
    .map_err(String::from)?;
    Ok(execution.total as u32)
}

fn format_address(addr: &mxr_core::types::Address) -> String {
    format!("{} <{}>", addr.name.as_deref().unwrap_or(""), addr.email)
}

pub(crate) async fn get_headers(state: &AppState, message_id: &MessageId) -> HandlerResult {
    match state.store.get_envelope(message_id).await? {
        Some(envelope) => {
            let body = state.store.get_body(message_id).await.ok().flatten();
            let mut headers = Vec::new();
            let from_addresses = body
                .as_ref()
                .and_then(|b| b.metadata.raw_headers.as_deref())
                .map(mxr_mail_parse::all_from_addresses)
                .filter(|addrs| !addrs.is_empty());
            if let Some(addrs) = from_addresses {
                for addr in &addrs {
                    headers.push(("From".to_string(), format_address(addr)));
                }
            } else {
                headers.push(("From".to_string(), format_address(&envelope.from)));
            }
            headers.push(("Subject".to_string(), envelope.subject.clone()));
            headers.push(("Date".to_string(), envelope.date.to_rfc3339()));
            for addr in &envelope.to {
                headers.push(("To".to_string(), format_address(addr)));
            }
            for addr in &envelope.cc {
                headers.push(("Cc".to_string(), format_address(addr)));
            }
            if let Some(mid) = &envelope.message_id_header {
                headers.push(("Message-ID".to_string(), mid.clone()));
            }
            if let Some(irt) = &envelope.in_reply_to {
                headers.push(("In-Reply-To".to_string(), irt.clone()));
            }
            let mut auth_results = None;
            if let Some(body) = body {
                if let Some(list_id) = body.metadata.list_id {
                    headers.push(("List-Id".to_string(), list_id));
                }
                if let Some(raw_headers) = body.metadata.raw_headers.as_deref() {
                    for auth_result in
                        mxr_mail_parse::arrival::boundary_auth_results_headers(raw_headers)
                    {
                        headers.push(("Authentication-Results".to_string(), auth_result));
                    }
                    if let Some(boundary) =
                        mxr_mail_parse::arrival::boundary_auth_results(raw_headers)
                    {
                        let trusted = state
                            .store
                            .message_arrival(message_id)
                            .await
                            .ok()
                            .flatten()
                            .is_some_and(|arrival| arrival.verified_host.is_some());
                        auth_results = Some(mxr_protocol::HeaderAuthResults {
                            dmarc: boundary.dmarc,
                            dkim: boundary.dkim,
                            spf: boundary.spf,
                            trusted,
                        });
                    }
                } else {
                    for auth_result in body.metadata.auth_results {
                        headers.push(("Authentication-Results".to_string(), auth_result));
                    }
                }
                if !body.metadata.content_language.is_empty() {
                    headers.push((
                        "Content-Language".to_string(),
                        body.metadata.content_language.join(", "),
                    ));
                }
            }
            Ok(ResponseData::Headers {
                headers,
                auth_results,
            })
        }
        None => Err(crate::handler::HandlerError::Message(
            "Not found".to_string(),
        )),
    }
}

pub(crate) async fn list_saved_searches(state: &AppState) -> HandlerResult {
    let searches = state.store.list_saved_searches().await?;
    Ok(ResponseData::SavedSearches { searches })
}

pub(crate) async fn list_subscriptions(
    state: &AppState,
    account_id: Option<&AccountId>,
    limit: u32,
    all_accounts: bool,
) -> HandlerResult {
    let resolved = match account_id {
        Some(account_id) => Some(account_id.clone()),
        None if all_accounts => None,
        None => state.default_account_id_opt(),
    };
    let subscriptions = state
        .store
        .list_subscriptions(resolved.as_ref(), limit)
        .await?;
    Ok(ResponseData::Subscriptions { subscriptions })
}

pub(crate) async fn list_storage_breakdown(
    state: &AppState,
    account_id: Option<&AccountId>,
    group_by: mxr_core::types::StorageGroupBy,
    limit: u32,
) -> HandlerResult {
    let resolved = account_id
        .cloned()
        .or_else(|| state.default_account_id_opt());
    let rows = state
        .store
        .storage_breakdown(resolved.as_ref(), group_by, limit)
        .await?;
    Ok(ResponseData::StorageBreakdown { rows })
}

pub(crate) async fn list_largest_messages(
    state: &AppState,
    account_id: Option<&AccountId>,
    since_days: Option<u32>,
    limit: u32,
) -> HandlerResult {
    let resolved = account_id
        .cloned()
        .or_else(|| state.default_account_id_opt());
    let since_unix = since_days.map(|d| chrono::Utc::now().timestamp() - i64::from(d) * 86_400);
    let rows = state
        .store
        .largest_messages(resolved.as_ref(), since_unix, limit)
        .await?;
    Ok(ResponseData::LargestMessages { rows })
}

pub(crate) async fn wrapped(
    state: &AppState,
    account_id: Option<&AccountId>,
    since_unix: i64,
    until_unix: i64,
    label: &str,
) -> HandlerResult {
    let resolved = account_id
        .cloned()
        .or_else(|| state.default_account_id_opt());
    let cache_key = crate::state::WrappedCacheKey {
        account_id: resolved.clone(),
        label: label.to_string(),
    };
    state.note_wrapped_read();
    if let Some(cached) = state.wrapped_cache_get(&cache_key) {
        return Ok(ResponseData::Wrapped {
            summary: (*cached).clone(),
        });
    }
    let generation = state.wrapped_cache_generation();
    let summary = state
        .store
        .wrapped_summary(resolved.as_ref(), since_unix, until_unix, label)
        .await?;
    state.wrapped_cache_put(cache_key, std::sync::Arc::new(summary.clone()), generation);
    Ok(ResponseData::Wrapped { summary })
}

pub(crate) async fn list_stale_threads(
    state: &AppState,
    account_id: Option<&AccountId>,
    perspective: mxr_core::types::StaleBallInCourt,
    older_than_days: u32,
    within_days: u32,
    limit: u32,
) -> HandlerResult {
    let resolved = account_id
        .cloned()
        .or_else(|| state.default_account_id_opt());
    let now = chrono::Utc::now().timestamp();
    let older_than_unix = now - i64::from(older_than_days) * 86_400;
    let within_unix = now - i64::from(within_days) * 86_400;
    let rows = state
        .store
        .list_stale_threads(
            resolved.as_ref(),
            perspective,
            older_than_unix,
            within_unix,
            limit,
        )
        .await?;
    Ok(ResponseData::StaleThreads { rows })
}

pub(crate) async fn list_contact_asymmetry(
    state: &AppState,
    account_id: Option<&AccountId>,
    min_inbound: u32,
    limit: u32,
) -> HandlerResult {
    let resolved = account_id
        .cloned()
        .or_else(|| state.default_account_id_opt());
    let rows = state
        .store
        .list_contact_asymmetry(resolved.as_ref(), min_inbound, limit)
        .await?;
    Ok(ResponseData::ContactAsymmetry { rows })
}

pub(crate) async fn list_contact_decay(
    state: &AppState,
    account_id: Option<&AccountId>,
    threshold_days: u32,
    max_lookback_days: u32,
    limit: u32,
) -> HandlerResult {
    let resolved = account_id
        .cloned()
        .or_else(|| state.default_account_id_opt());
    let rows = state
        .store
        .list_contact_decay(resolved.as_ref(), threshold_days, max_lookback_days, limit)
        .await?;
    Ok(ResponseData::ContactDecay { rows })
}

pub(crate) async fn refresh_contacts(state: &AppState) -> HandlerResult {
    let rows = crate::handler::places::refresh_contacts(state, true).await?;
    Ok(ResponseData::RefreshedContacts { rows })
}

pub(crate) async fn recompute_link_counts(state: &AppState) -> HandlerResult {
    let mut after: Option<MessageId> = None;
    let page_size: u32 = 200;
    let mut updated: u32 = 0;
    loop {
        let envelopes = state
            .store
            .list_envelopes_for_reindex(after.as_ref(), page_size)
            .await?;
        if envelopes.is_empty() {
            break;
        }
        after = envelopes.last().map(|envelope| envelope.id.clone());
        for envelope in &envelopes {
            let body = match state.store.get_body(&envelope.id).await {
                Ok(Some(body)) => body,
                Ok(None) => continue,
                Err(error) => {
                    tracing::warn!(message_id = %envelope.id, "recompute_link_counts: get_body failed: {error}");
                    continue;
                }
            };
            let metrics = mxr_sync::links::body_link_metrics(&body);
            if let Err(error) = state
                .store
                .update_link_metrics(&envelope.id, metrics.link_count, metrics.body_word_count)
                .await
            {
                tracing::warn!(message_id = %envelope.id, "recompute_link_counts: update failed: {error}");
                continue;
            }
            updated += 1;
        }
        if (envelopes.len() as u32) < page_size {
            break;
        }
    }
    tracing::info!(updated, "recompute_link_counts complete");
    Ok(ResponseData::Ack)
}

pub(crate) async fn rebuild_analytics(state: &AppState) -> HandlerResult {
    use mxr_core::types::AccountAddressLookup;
    let operation_id = uuid::Uuid::now_v7().to_string();
    let operation = "rebuild-analytics".to_string();
    const TOTAL_STEPS: u32 = 6;

    emit_operation_event(
        state,
        DaemonEvent::OperationStarted {
            operation_id: operation_id.clone(),
            operation: operation.clone(),
            account_id: None,
            message: "Starting analytics rebuild".to_string(),
        },
    );

    let address_cache_ready = state.refresh_account_addresses().await;
    let lookup = state.account_addresses.clone();

    let progress = |current: u32, message: String| DaemonEvent::OperationProgress {
        operation_id: operation_id.clone(),
        operation: operation.clone(),
        account_id: None,
        current,
        total: Some(TOTAL_STEPS),
        message,
    };
    let fail = |error: &str, retryable: bool| DaemonEvent::OperationFailed {
        operation_id: operation_id.clone(),
        operation: operation.clone(),
        account_id: None,
        error: error.to_string(),
        retryable,
    };

    if !address_cache_ready {
        let err = "account address cache could not be rebuilt; direction reclassification skipped";
        emit_operation_event(state, fail(err, true));
        return Err(crate::handler::HandlerError::Message(err.to_string()));
    }
    emit_operation_event(
        state,
        progress(1, "Reclassifying unknown directions".into()),
    );
    let directions_reclassified = match state
        .store
        .reclassify_unknown_directions(|account_id, email| {
            lookup.is_account_address(account_id, email)
        })
        .await
    {
        Ok(n) => n,
        Err(e) => {
            let err = e.to_string();
            emit_operation_event(state, fail(&err, true));
            return Err(crate::handler::HandlerError::Message(err));
        }
    };

    emit_operation_event(state, progress(2, "Backfilling message list_ids".into()));
    let list_ids_backfilled = match state.store.backfill_message_list_ids().await {
        Ok(n) => n,
        Err(e) => {
            let err = e.to_string();
            emit_operation_event(state, fail(&err, true));
            return Err(crate::handler::HandlerError::Message(err));
        }
    };

    emit_operation_event(
        state,
        progress(3, "Backfilling reply pairs from messages".into()),
    );
    let backfilled = match state.store.backfill_reply_pairs_from_messages().await {
        Ok(n) => n,
        Err(e) => {
            let err = e.to_string();
            emit_operation_event(state, fail(&err, true));
            return Err(crate::handler::HandlerError::Message(err));
        }
    };

    emit_operation_event(state, progress(4, "Reconciling pending reply pairs".into()));
    let pending_resolved = match state.store.reconcile_reply_pair_pending().await {
        Ok(n) => n,
        Err(e) => {
            let err = e.to_string();
            emit_operation_event(state, fail(&err, true));
            return Err(crate::handler::HandlerError::Message(err));
        }
    };
    let reply_pairs_resolved = backfilled + pending_resolved;

    emit_operation_event(
        state,
        progress(5, "Backfilling business-hours latency".into()),
    );
    let business_hours_backfilled = match state.store.backfill_business_hours_latency().await {
        Ok(n) => n,
        Err(e) => {
            let err = e.to_string();
            emit_operation_event(state, fail(&err, true));
            return Err(crate::handler::HandlerError::Message(err));
        }
    };

    emit_operation_event(state, progress(6, "Refreshing contacts table".into()));
    let contacts_rows = match state.store.rebuild_contacts().await {
        Ok(n) => n,
        Err(e) => {
            let err = e.to_string();
            emit_operation_event(state, fail(&err, true));
            return Err(crate::handler::HandlerError::Message(err));
        }
    };

    emit_operation_event(
        state,
        DaemonEvent::OperationCompleted {
            operation_id,
            operation,
            account_id: None,
            message: format!(
                "Rebuild complete: {directions_reclassified} directions, \
                 {list_ids_backfilled} list_ids, {reply_pairs_resolved} reply pairs, \
                 {business_hours_backfilled} business-hours, {contacts_rows} contacts"
            ),
        },
    );

    Ok(ResponseData::AnalyticsRebuildSummary {
        directions_reclassified,
        list_ids_backfilled,
        reply_pairs_resolved,
        business_hours_backfilled,
        contacts_rows,
    })
}

pub(crate) async fn list_response_time(
    state: &AppState,
    account_id: Option<&AccountId>,
    direction: mxr_core::types::ResponseTimeDirection,
    counterparty: Option<&str>,
    since_days: Option<u32>,
) -> HandlerResult {
    let resolved = account_id
        .cloned()
        .or_else(|| state.default_account_id_opt());
    let summary = state
        .store
        .list_response_time(resolved.as_ref(), direction, counterparty, since_days)
        .await?;
    Ok(ResponseData::ResponseTime { summary })
}

pub(crate) async fn list_account_addresses(
    state: &AppState,
    account_id: &AccountId,
) -> HandlerResult {
    let addresses = state.store.list_account_addresses(account_id).await?;
    Ok(ResponseData::AccountAddresses { addresses })
}

pub(crate) async fn add_account_address(
    state: &AppState,
    account_id: &AccountId,
    email: &str,
    primary: bool,
    dry_run: bool,
) -> HandlerResult {
    if dry_run {
        let owned =
            owned_addresses_after_change(&state.store, account_id, Some(email), None).await?;
        return Ok(address_changed(
            preview_account_directions(state, account_id, &owned).await?,
        ));
    }
    let _change = state.sweep_gate.change([account_id]).await;
    state
        .store
        .add_account_address(account_id, email, primary)
        .await?;
    state.refresh_account_addresses().await;
    let changes = settle_address_change(state, account_id).await?;
    crate::chimes::emit_daemon_event(
        state,
        mxr_protocol::DaemonEvent::AccountAddressesChanged {
            account_id: account_id.clone(),
        },
    );
    Ok(address_changed(changes))
}

pub(crate) async fn remove_account_address(
    state: &AppState,
    account_id: &AccountId,
    email: &str,
    dry_run: bool,
) -> HandlerResult {
    if dry_run {
        let is_primary = state
            .store
            .list_account_addresses(account_id)
            .await?
            .iter()
            .any(|address| address.is_primary && address.email == email);
        if is_primary {
            return Err(sqlx::Error::Protocol(PRIMARY_REMOVAL_REFUSED.to_string()).into());
        }
        let owned =
            owned_addresses_after_change(&state.store, account_id, None, Some(email)).await?;
        return Ok(address_changed(
            preview_account_directions(state, account_id, &owned).await?,
        ));
    }
    let _change = state.sweep_gate.change([account_id]).await;
    state
        .store
        .remove_account_address(account_id, email)
        .await?;
    state.refresh_account_addresses().await;
    let changes = settle_address_change(state, account_id).await?;
    crate::chimes::emit_daemon_event(
        state,
        mxr_protocol::DaemonEvent::AccountAddressesChanged {
            account_id: account_id.clone(),
        },
    );
    Ok(address_changed(changes))
}

pub(crate) async fn set_primary_account_address(
    state: &AppState,
    account_id: &AccountId,
    email: &str,
) -> HandlerResult {
    let _change = state.sweep_gate.change([account_id]).await;
    state.store.set_primary_address(account_id, email).await?;
    state.refresh_account_addresses().await;
    let changes = settle_address_change(state, account_id).await?;
    crate::chimes::emit_daemon_event(
        state,
        mxr_protocol::DaemonEvent::AccountAddressesChanged {
            account_id: account_id.clone(),
        },
    );
    Ok(address_changed(changes))
}

fn address_changed(changes: AccountDirectionChanges) -> ResponseData {
    ResponseData::AccountAddressChanged {
        to_outbound: changes.to_outbound,
        to_inbound: changes.to_inbound,
    }
}

async fn preview_account_directions(
    state: &AppState,
    account_id: &AccountId,
    owned: &mxr_core::types::OwnedAddresses,
) -> Result<AccountDirectionChanges, sqlx::Error> {
    state
        .store
        .reclassify_account_directions(account_id, owned, false)
        .await
}

async fn settle_address_change(
    state: &AppState,
    account_id: &AccountId,
) -> Result<AccountDirectionChanges, sqlx::Error> {
    state.owe_direction_repair(account_id);
    let changes = reclassify_account_directions(state, account_id).await;
    refresh_direction_derived(state, account_id).await;
    changes
}

pub(crate) async fn reconcile_account_directions(
    state: &AppState,
    account_id: &AccountId,
) -> Result<AccountDirectionChanges, sqlx::Error> {
    let _change = state.sweep_gate.change([account_id]).await;
    match reclassify_account_directions(state, account_id).await {
        Ok(changes) => Ok(changes),
        Err(error) => {
            state.owe_direction_repair(account_id);
            Err(error)
        }
    }
}

pub(crate) async fn reclassify_account_directions(
    state: &AppState,
    account_id: &AccountId,
) -> Result<AccountDirectionChanges, sqlx::Error> {
    let owned = state.owned_addresses(account_id).await?;
    state
        .store
        .reclassify_account_directions(account_id, &owned, true)
        .await
}

pub(crate) async fn refresh_direction_derived(state: &AppState, account_id: &AccountId) {
    state.wrapped_cache_clear();
    if let Err(error) = state
        .contacts_refresh
        .enqueue_accounts(std::slice::from_ref(account_id))
        .await
    {
        tracing::warn!(account = %account_id, %error, "contacts refresh not queued after an address change");
    }
}

pub(crate) async fn semantic_status(state: &AppState) -> HandlerResult {
    let snapshot = state
        .semantic
        .status_snapshot()
        .await
        .map_err(|e| e.to_string())?;
    Ok(ResponseData::SemanticStatus { snapshot })
}

pub(crate) async fn llm_status(state: &AppState) -> HandlerResult {
    let config = state.config_snapshot().llm;
    let capabilities = state.llm.capabilities();
    let api_key_env = (!config.api_key_env.is_empty()).then_some(config.api_key_env.clone());
    let features = super::llm_routes::feature_statuses(state);
    let keys = super::llm_routes::key_statuses();
    let base_routed = config.enabled
        && !mxr_config::is_demo_instance()
        && super::llm_routes::base_model_routed(&config);
    let api_key_present = if base_routed {
        keys.iter().any(|key| key.present)
    } else {
        api_key_env
            .as_deref()
            .and_then(|name| std::env::var(name).ok())
            .is_some_and(|value| !value.is_empty())
    };
    let fallback_model = config
        .fallback
        .as_ref()
        .map(|fallback| fallback.model.trim().to_string())
        .filter(|model| !model.is_empty());
    let fallback_error = crate::state::llm_fallback(&config).err();
    let snapshot = mxr_protocol::LlmStatusSnapshot {
        enabled: config.enabled,
        provider: if !config.enabled {
            "noop".to_string()
        } else if base_routed {
            "routed".to_string()
        } else {
            "openai_compatible".to_string()
        },
        model: state.llm.model_name(),
        configured_model: config.model,
        base_url: (config.enabled && !base_routed).then_some(config.base_url),
        policy_key: None,
        api_key_env: api_key_env.filter(|_| !base_routed),
        api_key_present,
        context_window: capabilities.context_window,
        supports_streaming: capabilities.supports_streaming,
        request_timeout_secs: config.request_timeout_secs,
        allow_cloud_relationship_data: config.allow_cloud_relationship_data,
        observations: state
            .llm
            .observations()
            .into_iter()
            .map(|(feature, outcome)| {
                use mxr_llm::{CompletionObservation, LlmFailureKind};
                use mxr_protocol::{LlmFailureKindData, LlmObservationData, LlmObservationStatus};
                let feature = feature.map_or_else(
                    || "default".to_string(),
                    |feature| feature.key().to_string(),
                );
                match outcome {
                    CompletionObservation::Succeeded => LlmObservationData {
                        feature,
                        status: LlmObservationStatus::Succeeded,
                        failure: None,
                    },
                    CompletionObservation::Failed(kind) => LlmObservationData {
                        feature,
                        status: LlmObservationStatus::Failed,
                        failure: Some(match kind {
                            LlmFailureKind::Unreachable => LlmFailureKindData::Unreachable,
                            LlmFailureKind::RateLimited => LlmFailureKindData::RateLimited,
                            LlmFailureKind::Timeout => LlmFailureKindData::Timeout,
                            LlmFailureKind::Unauthorized => LlmFailureKindData::Unauthorized,
                            LlmFailureKind::Empty => LlmFailureKindData::Empty,
                            LlmFailureKind::Other => LlmFailureKindData::Other,
                        }),
                    },
                }
            })
            .collect(),
        features,
        keys,
        fallback_model,
        fallback_error,
        background_paused_until: state
            .llm
            .background_paused_until()
            .map(chrono::DateTime::<chrono::Utc>::from),
        background_live_only: true,
        backfill_held: state
            .llm
            .backfill_holds()
            .into_iter()
            .map(|(job, inputs)| mxr_protocol::LlmBackfillHeldData {
                job: job.key().to_string(),
                inputs,
            })
            .collect(),
    };
    Ok(ResponseData::LlmStatus { snapshot })
}

pub(crate) async fn llm_config(state: &AppState) -> HandlerResult {
    Ok(ResponseData::LlmConfig {
        config: llm_config_data(state.config_snapshot().llm),
    })
}

pub(crate) async fn update_llm_config(state: &AppState, config: LlmConfigData) -> HandlerResult {
    let saved = state
        .try_mutate_config(|current| {
            current.llm = normalize_llm_config(config, &current.llm)?;
            Ok(())
        })
        .await?;
    Ok(ResponseData::LlmConfig {
        config: llm_config_data(saved.llm),
    })
}

fn llm_config_data(config: mxr_config::LlmConfig) -> LlmConfigData {
    let models = config.assistant_model_ids();
    LlmConfigData {
        enabled: config.enabled,
        base_url: config.base_url,
        model: config.model,
        compose_model: config
            .compose
            .as_ref()
            .and_then(|compose| compose.model.clone()),
        models: Some(models),
        api_key_env: config.api_key_env,
        context_window: config.context_window,
        request_timeout_secs: config.request_timeout_secs,
        allow_cloud_relationship_data: config.allow_cloud_relationship_data,
        overrides: Some(llm_overrides_data(config.overrides)),
    }
}

fn llm_overrides_data(overrides: mxr_config::LlmOverrides) -> LlmOverridesData {
    LlmOverridesData {
        summarize: overrides.summarize.map(llm_override_data),
        relationship_summary: overrides.relationship_summary.map(llm_override_data),
        commitments: overrides.commitments.map(llm_override_data),
        asks: overrides.asks.map(llm_override_data),
        draft_assist: overrides.draft_assist.map(llm_override_data),
        draft_new: overrides.draft_new.map(llm_override_data),
        draft_refine: overrides.draft_refine.map(llm_override_data),
        humanize_rewrite: overrides.humanize_rewrite.map(llm_override_data),
        answer_coverage: overrides.answer_coverage.map(llm_override_data),
        archive_ask: overrides.archive_ask.map(llm_override_data),
        decision_log: overrides.decision_log.map(llm_override_data),
        briefing: overrides.briefing.map(llm_override_data),
        delivery_extraction: overrides.delivery_extraction.map(llm_override_data),
        assistant: overrides.assistant.map(llm_override_data),
    }
}

fn llm_override_data(config: mxr_config::LlmOverrideConfig) -> LlmOverrideData {
    LlmOverrideData {
        enabled: config.enabled,
        base_url: config.base_url,
        model: config.model,
        api_key_env: config.api_key_env,
        context_window: config.context_window,
        request_timeout_secs: config.request_timeout_secs,
    }
}

fn normalize_llm_config(
    config: LlmConfigData,
    current: &mxr_config::LlmConfig,
) -> Result<mxr_config::LlmConfig, String> {
    let base_url = config.base_url.trim().trim_end_matches('/').to_string();
    if base_url.is_empty() {
        return Err("llm.base_url must not be empty".to_string());
    }
    let parsed = url::Url::parse(&base_url).map_err(|e| format!("invalid llm.base_url: {e}"))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err("llm.base_url must use http or https".to_string());
    }

    let model = config.model.trim().to_string();
    if model.is_empty() {
        return Err("llm.model must not be empty".to_string());
    }
    if config.context_window == 0 {
        return Err("llm.context_window must be greater than 0".to_string());
    }
    if config.request_timeout_secs == 0 {
        return Err("llm.request_timeout_secs must be greater than 0".to_string());
    }

    let mut catalogue = current.clone();
    if let Some(models) = config.models {
        catalogue.models = models;
    }
    let models = catalogue.assistant_model_ids();
    let compose = match config.compose_model {
        Some(model) if !model.trim().is_empty() => Some(mxr_config::LlmComposeConfig {
            model: Some(model.trim().to_string()),
        }),
        Some(_) => None,
        None => current.compose.clone(),
    };
    if let Some(model) = compose
        .as_ref()
        .and_then(|compose| compose.model.as_deref())
    {
        if !models.iter().any(|choice| choice == model) {
            return Err(format!(
                "llm.compose.model `{model}` must be in llm.models: {}",
                models.join(", ")
            ));
        }
    }

    Ok(mxr_config::LlmConfig {
        enabled: config.enabled,
        base_url,
        model,
        compose,
        api_key_env: config.api_key_env.trim().to_string(),
        context_window: config.context_window,
        request_timeout_secs: config.request_timeout_secs,
        background_request_timeout_secs: current.background_request_timeout_secs,
        allow_cloud_relationship_data: config.allow_cloud_relationship_data,
        gist_concurrency: current.gist_concurrency,
        fallback: current.fallback.clone(),
        models,
        overrides: match config.overrides {
            Some(overrides) => normalize_llm_overrides(overrides)?,
            None => current.overrides.clone(),
        },
    })
}

fn normalize_llm_overrides(config: LlmOverridesData) -> Result<mxr_config::LlmOverrides, String> {
    Ok(mxr_config::LlmOverrides {
        summarize: normalize_llm_override(config.summarize)?,
        relationship_summary: normalize_llm_override(config.relationship_summary)?,
        commitments: normalize_llm_override(config.commitments)?,
        asks: normalize_llm_override(config.asks)?,
        draft_assist: normalize_llm_override(config.draft_assist)?,
        draft_new: normalize_llm_override(config.draft_new)?,
        draft_refine: normalize_llm_override(config.draft_refine)?,
        humanize_rewrite: normalize_llm_override(config.humanize_rewrite)?,
        answer_coverage: normalize_llm_override(config.answer_coverage)?,
        archive_ask: normalize_llm_override(config.archive_ask)?,
        decision_log: normalize_llm_override(config.decision_log)?,
        briefing: normalize_llm_override(config.briefing)?,
        delivery_extraction: normalize_llm_override(config.delivery_extraction)?,
        assistant: normalize_llm_override(config.assistant)?,
    })
}

fn normalize_llm_override(
    config: Option<LlmOverrideData>,
) -> Result<Option<mxr_config::LlmOverrideConfig>, String> {
    let Some(config) = config else {
        return Ok(None);
    };
    let base_url = normalize_optional_string(config.base_url);
    if let Some(base_url) = &base_url {
        let parsed =
            url::Url::parse(base_url).map_err(|e| format!("invalid llm override base_url: {e}"))?;
        if !matches!(parsed.scheme(), "http" | "https") {
            return Err("llm override base_url must use http or https".to_string());
        }
    }
    if config.context_window == Some(0) {
        return Err("llm override context_window must be greater than 0".to_string());
    }
    if config.request_timeout_secs == Some(0) {
        return Err("llm override request_timeout_secs must be greater than 0".to_string());
    }
    let override_config = mxr_config::LlmOverrideConfig {
        enabled: config.enabled,
        base_url,
        model: normalize_optional_string(config.model),
        api_key_env: normalize_optional_string(config.api_key_env),
        context_window: config.context_window,
        request_timeout_secs: config.request_timeout_secs,
    };
    if override_config.enabled.is_none()
        && override_config.base_url.is_none()
        && override_config.model.is_none()
        && override_config.api_key_env.is_none()
        && override_config.context_window.is_none()
        && override_config.request_timeout_secs.is_none()
    {
        return Ok(None);
    }
    Ok(Some(override_config))
}

fn normalize_optional_string(value: Option<String>) -> Option<String> {
    value
        .map(|value| value.trim().trim_end_matches('/').to_string())
        .filter(|value| !value.is_empty())
}

pub(crate) async fn enable_semantic(state: &AppState, enabled: bool) -> HandlerResult {
    state
        .mutate_config(|config| {
            config.search.semantic.enabled = enabled;
        })
        .await?;
    if enabled {
        let profile = state.config_snapshot().search.semantic.active_profile;
        if let Err(error) = state.semantic.use_profile(profile).await {
            tracing::warn!(profile = profile.as_str(), %error, "semantic enable saved; profile activation deferred");
        }
    }
    semantic_status(state).await
}

pub(crate) async fn install_semantic_profile(
    state: &AppState,
    profile: SemanticProfile,
) -> HandlerResult {
    state
        .semantic
        .install_profile(profile)
        .await
        .map_err(|e| e.to_string())?;
    semantic_status(state).await
}

pub(crate) async fn use_semantic_profile(
    state: &AppState,
    profile: SemanticProfile,
) -> HandlerResult {
    state
        .mutate_config(|config| {
            config.search.semantic.enabled = true;
            config.search.semantic.active_profile = profile;
        })
        .await?;
    if let Err(error) = state.semantic.use_profile(profile).await {
        tracing::warn!(profile = profile.as_str(), %error, "semantic profile selected; activation deferred");
    }
    semantic_status(state).await
}

pub(crate) async fn reindex_semantic(state: &AppState, force: bool) -> HandlerResult {
    state
        .semantic
        .reindex(force)
        .await
        .map_err(|e| e.to_string())?;
    semantic_status(state).await
}

pub(crate) async fn backfill_semantic(state: &AppState) -> HandlerResult {
    state
        .semantic
        .backfill_active()
        .await
        .map_err(|e| e.to_string())?;
    semantic_status(state).await
}

pub(crate) async fn create_saved_search(
    state: &AppState,
    name: &str,
    query: &str,
    account_id: Option<AccountId>,
    search_mode: SearchMode,
) -> HandlerResult {
    if state.store.get_saved_search_by_name(name).await?.is_some() {
        return Err(format!("A saved search named '{name}' already exists").into());
    }
    let search = mxr_core::types::SavedSearch {
        id: mxr_core::SavedSearchId::new(),
        account_id,
        name: name.to_string(),
        query: query.to_string(),
        search_mode,
        sort: mxr_core::types::SortOrder::DateDesc,
        icon: None,
        position: 0,
        created_at: chrono::Utc::now(),
    };
    state.store.insert_saved_search(&search).await?;
    Ok(ResponseData::SavedSearchData { search })
}

pub(crate) async fn update_saved_search(
    state: &AppState,
    name: &str,
    update: mxr_store::SavedSearchUpdate<'_>,
) -> HandlerResult {
    if let Some(new_name) = update.new_name.filter(|new_name| *new_name != name) {
        if state
            .store
            .get_saved_search_by_name(new_name)
            .await?
            .is_some()
        {
            return Err(format!("A saved search named '{new_name}' already exists").into());
        }
    }
    let updated = state
        .store
        .update_saved_search_by_name(name, update)
        .await?
        .ok_or_else(|| format!("Saved search '{name}' not found"))?;
    Ok(ResponseData::SavedSearchData { search: updated })
}

pub(crate) async fn delete_saved_search(state: &AppState, name: &str) -> HandlerResult {
    match state.store.delete_saved_search_by_name(name).await? {
        true => Ok(ResponseData::Ack),
        false => Err(format!("Saved search '{name}' not found").into()),
    }
}

pub(crate) async fn run_saved_search(
    state: &AppState,
    name: &str,
    limit: u32,
    offset: u32,
    account_id: Option<&AccountId>,
) -> HandlerResult {
    let saved = state
        .store
        .get_saved_search_by_name(name)
        .await?
        .ok_or_else(|| format!("Saved search '{name}' not found"))?;
    let execution = execute_search_or_fallback(
        state,
        &saved.query,
        limit as usize,
        offset as usize,
        account_id.or(saved.account_id.as_ref()),
        saved.search_mode,
        SortOrder::DateDesc,
        false,
    )
    .await?;
    Ok(ResponseData::SearchResults {
        results: search_result_items(execution.results, execution.executed_mode),
        total: execution.total as u32,
        has_more: execution.has_more,
        next_offset: execution.next_offset.map(|value| value as u32),
        explain: None,
        limit: Some(limit),
        degraded: execution.degraded,
    })
}

pub(crate) async fn list_saved_search_threads(
    state: &AppState,
    name: &str,
    account_id: Option<&AccountId>,
    limit: u32,
    offset: u32,
    sort: SortOrder,
) -> HandlerResult {
    const SEARCH_BATCH: usize = 500;
    const MAX_SCANNED_RESULTS: usize = 10_000;

    let saved = state
        .store
        .get_saved_search_by_name(name)
        .await?
        .ok_or_else(|| format!("Saved search '{name}' not found"))?;
    let effective_account = account_id.or(saved.account_id.as_ref());
    let target_threads = (offset as usize).saturating_add(limit as usize);

    let mut ordered_threads: Vec<mxr_core::ThreadId> = Vec::new();
    let mut seen_threads: std::collections::HashSet<mxr_core::ThreadId> =
        std::collections::HashSet::new();
    let mut matched_by_thread: HashMap<mxr_core::ThreadId, Vec<mxr_core::MessageId>> =
        HashMap::new();
    let mut search_offset: usize = 0;
    let mut last_degraded = None;
    let mut scan_has_more = false;

    while search_offset < MAX_SCANNED_RESULTS {
        let execution = execute_search_or_fallback(
            state,
            &saved.query,
            SEARCH_BATCH,
            search_offset,
            effective_account,
            saved.search_mode,
            sort.clone(),
            false,
        )
        .await?;
        last_degraded = last_degraded.or(execution.degraded);
        let batch_len = execution.results.len();
        for item in search_result_items(execution.results, execution.executed_mode) {
            if seen_threads.insert(item.thread_id.clone()) {
                ordered_threads.push(item.thread_id.clone());
            }
            let ids = matched_by_thread.entry(item.thread_id).or_default();
            if !ids.contains(&item.message_id) {
                ids.push(item.message_id);
            }
        }
        if !execution.has_more || batch_len == 0 {
            scan_has_more = false;
            break;
        }
        scan_has_more = true;
        search_offset = execution
            .next_offset
            .unwrap_or_else(|| search_offset.saturating_add(batch_len));
    }

    let page_thread_ids: Vec<mxr_core::ThreadId> = ordered_threads
        .iter()
        .skip(offset as usize)
        .take(limit as usize)
        .cloned()
        .collect();
    let has_more = ordered_threads.len() > target_threads || scan_has_more;

    let mut threads = if page_thread_ids.is_empty() {
        Vec::new()
    } else {
        state.store.get_threads_batch(&page_thread_ids).await?
    };
    threads.sort_by_key(|thread| {
        page_thread_ids
            .iter()
            .position(|id| id == &thread.id)
            .unwrap_or(usize::MAX)
    });
    let scope_message_ids: Vec<mxr_core::MessageId> = page_thread_ids
        .iter()
        .flat_map(|tid| matched_by_thread.remove(tid).unwrap_or_default())
        .collect();

    Ok(ResponseData::Threads {
        threads,
        scope_message_ids: Some(scope_message_ids),
        has_more: Some(has_more),
        degraded: last_degraded,
    })
}

const STATUS_SNAPSHOT_BUDGET: std::time::Duration = std::time::Duration::from_secs(2);

pub(crate) async fn get_status(state: &AppState) -> HandlerResult {
    get_status_within_budget(
        state,
        STATUS_SNAPSHOT_BUDGET,
        collect_status_snapshot(state),
    )
    .await
}

pub(crate) async fn get_status_within_budget(
    state: &AppState,
    budget: std::time::Duration,
    snapshot: impl std::future::Future<Output = Result<StatusSnapshotFields, String>>,
) -> HandlerResult {
    let (accounts, total_messages, sync_statuses, degraded) =
        match tokio::time::timeout(budget, snapshot).await {
            Ok(Ok((accounts, total_messages, sync_statuses))) => {
                (accounts, total_messages, sync_statuses, false)
            }
            Ok(Err(e)) => return Err(crate::handler::HandlerError::Message(e)),
            Err(_elapsed) => {
                let readers = state.store.reader();
                tracing::warn!(
                    budget_ms = budget.as_millis(),
                    reader_pool_size = readers.size(),
                    reader_pool_idle = readers.num_idle(),
                    "status snapshot exceeded its budget; returning degraded status"
                );
                (Vec::new(), 0, Vec::new(), true)
            }
        };
    let repair_required = if degraded {
        false
    } else {
        crate::server::search_requires_repair(state, total_messages).await
    };
    let semantic_runtime = state.semantic.runtime_metrics().ok().map(|mut runtime| {
        runtime.power_saving = runtime
            .power_saving
            .or_else(|| *state.sorting_power_saving.lock());
        runtime
    });
    let recovery = if degraded {
        None
    } else {
        tokio::time::timeout(budget, state.store.recovery_status())
            .await
            .ok()
            .and_then(Result::ok)
    };
    Ok(ResponseData::Status {
        recovery_supported: true,
        recovery,
        workspace_owner_supported: true,
        draft_revision_supported: true,
        send_outcome_supported: true,
        archive_recovery_supported: true,
        attachment_transfer_supported: true,
        draft_attachment_upload_supported: true,
        uptime_secs: state.uptime_secs(),
        accounts,
        total_messages,
        daemon_pid: Some(std::process::id()),
        sync_statuses,
        protocol_version: IPC_PROTOCOL_VERSION,
        daemon_version: Some(crate::server::current_daemon_version().to_string()),
        daemon_build_id: Some(crate::server::current_build_id()),
        repair_required,
        semantic_runtime,
        feature_health: Some(feature_health_report(state, search_worker_failed(state))),
        degraded,
    })
}

pub(crate) async fn sync_now(
    state: &std::sync::Arc<AppState>,
    account_id: Option<&AccountId>,
    background: bool,
) -> HandlerResult {
    let operation_id = uuid::Uuid::now_v7().to_string();
    let operation = "sync".to_string();
    let account_id = account_id.cloned();
    emit_operation_event(
        state,
        DaemonEvent::OperationStarted {
            operation_id: operation_id.clone(),
            operation: operation.clone(),
            account_id: account_id.clone(),
            message: "Starting sync".to_string(),
        },
    );

    let provider = match state.get_provider(account_id.as_ref()) {
        Ok(provider) => provider.clone(),
        Err(error) => {
            emit_operation_event(
                state,
                DaemonEvent::OperationFailed {
                    operation_id,
                    operation,
                    account_id,
                    error: error.clone(),
                    retryable: false,
                },
            );
            return Err(crate::handler::HandlerError::Message(error));
        }
    };

    let sync_operation = crate::loops::SyncOperation {
        operation_id: operation_id.clone(),
        operation: operation.clone(),
        account_id: account_id.clone(),
    };

    if background {
        start_background_sync(state, provider, sync_operation, true, false).await?;
        return Ok(ResponseData::Ack);
    }

    let pass = crate::loops::begin_sync_pass(
        state,
        provider,
        Some(sync_operation),
        crate::loops::SyncStarter::BlockingClient,
    )
    .await;
    let (pass, result) = match crate::loops::run_sync_pass(pass, MANUAL_SYNC_TIMEOUT).await {
        crate::loops::SyncWait::Finished { pass, result } => (pass, result),
        crate::loops::SyncWait::Detached => {
            let error = format!(
                "sync did not finish within {MANUAL_SYNC_TIMEOUT:?}; it is still running in the background — check `mxr sync status`"
            );
            emit_operation_event(
                state,
                DaemonEvent::OperationFailed {
                    operation_id,
                    operation,
                    account_id,
                    error: error.clone(),
                    retryable: false,
                },
            );
            return Err(crate::handler::HandlerError::Message(error));
        }
    };
    match crate::loops::finalize_sync_pass(pass, result).await {
        Ok(_) => Ok(ResponseData::Ack),
        Err(error) => Err(crate::handler::HandlerError::Message(error.to_string())),
    }
}

async fn start_background_sync(
    state: &std::sync::Arc<AppState>,
    provider: std::sync::Arc<dyn mxr_core::MailSyncProvider>,
    operation: crate::loops::SyncOperation,
    report_join: bool,
    report_start: bool,
) -> Result<bool, crate::handler::HandlerError> {
    let account_id = provider.account_id().clone();
    let Some(mut claim) = AppState::claim_background_sync(state, &account_id) else {
        tracing::info!(account = %account_id, "background sync already running; joining it");
        if report_join {
            emit_operation_event(
                state,
                DaemonEvent::OperationCompleted {
                    operation_id: operation.operation_id,
                    operation: operation.operation,
                    account_id: operation.account_id,
                    message: "Sync already running".to_string(),
                },
            );
        }
        return Ok(false);
    };
    if report_start {
        emit_operation_event(
            state,
            DaemonEvent::OperationStarted {
                operation_id: operation.operation_id.clone(),
                operation: operation.operation.clone(),
                account_id: Some(account_id.clone()),
                message: "Starting sync".to_string(),
            },
        );
    }
    let _ = state
        .store
        .upsert_sync_runtime_status(
            &account_id,
            &SyncRuntimeStatusUpdate {
                sync_in_progress: Some(true),
                ..Default::default()
            },
        )
        .await;
    let task_state = state.clone();
    tokio::spawn(async move {
        let pass = crate::loops::begin_sync_pass(
            &task_state,
            provider,
            Some(operation),
            crate::loops::SyncStarter::BackgroundClient,
        )
        .await;
        claim.mark_started();
        match crate::loops::run_sync_pass(pass, MANUAL_SYNC_TIMEOUT).await {
            crate::loops::SyncWait::Finished { pass, result } => {
                let _ = crate::loops::finalize_sync_pass(pass, result).await;
            }
            crate::loops::SyncWait::Detached => {}
        }
        claim.mark_handed_off();
    });
    Ok(true)
}

async fn sync_targets(
    state: &std::sync::Arc<AppState>,
    allowed_account_ids: Option<&[AccountId]>,
) -> Result<Vec<mxr_protocol::SyncTarget>, crate::handler::HandlerError> {
    let allowed = allowed_account_ids.map(|ids| {
        ids.iter()
            .cloned()
            .collect::<std::collections::HashSet<_>>()
    });
    let mut targets = state
        .store
        .list_accounts()
        .await?
        .into_iter()
        .filter(|account| account.enabled && account.sync_backend.is_some())
        .filter(|account| allowed.as_ref().is_none_or(|ids| ids.contains(&account.id)))
        .map(|account| mxr_protocol::SyncTarget {
            provider_available: state.sync_provider_for_account(&account.id).is_some(),
            account_id: account.id,
            account_name: account.name,
        })
        .collect::<Vec<_>>();
    targets.sort_by(|left, right| {
        left.account_name.cmp(&right.account_name).then_with(|| {
            left.account_id
                .to_string()
                .cmp(&right.account_id.to_string())
        })
    });
    Ok(targets)
}

pub(crate) async fn preview_sync_all(
    state: &std::sync::Arc<AppState>,
    allowed_account_ids: Option<&[AccountId]>,
) -> HandlerResult {
    Ok(ResponseData::SyncPlan {
        targets: sync_targets(state, allowed_account_ids).await?,
    })
}

pub(crate) async fn sync_all(
    state: &std::sync::Arc<AppState>,
    allowed_account_ids: Option<&[AccountId]>,
) -> HandlerResult {
    let targets = sync_targets(state, allowed_account_ids).await?;
    let mut results = Vec::with_capacity(targets.len());
    for target in targets {
        let result = match state.sync_provider_for_account(&target.account_id) {
            Some(provider) => {
                let operation = crate::loops::SyncOperation {
                    operation_id: uuid::Uuid::now_v7().to_string(),
                    operation: "sync".to_string(),
                    account_id: Some(target.account_id.clone()),
                };
                match start_background_sync(state, provider, operation, false, true).await {
                    Ok(true) => mxr_protocol::SyncAccountResultKind::Started,
                    Ok(false) => mxr_protocol::SyncAccountResultKind::Joined,
                    Err(error) => {
                        results.push(mxr_protocol::SyncAccountResult {
                            account_id: target.account_id,
                            account_name: target.account_name,
                            result: mxr_protocol::SyncAccountResultKind::Failed,
                            error: Some(error.to_string()),
                        });
                        continue;
                    }
                }
            }
            None => {
                results.push(mxr_protocol::SyncAccountResult {
                    account_id: target.account_id,
                    account_name: target.account_name,
                    result: mxr_protocol::SyncAccountResultKind::Failed,
                    error: Some("No sync provider configured for this enabled account".to_string()),
                });
                continue;
            }
        };
        results.push(mxr_protocol::SyncAccountResult {
            account_id: target.account_id,
            account_name: target.account_name,
            result,
            error: None,
        });
    }
    Ok(ResponseData::SyncBatch { results })
}

#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct AnalyticsBackfillReport {
    pub directions_reclassified: u32,
    pub list_ids_backfilled: u32,
    pub reply_pairs_resolved: u32,
    pub business_hours_backfilled: u32,
    pub startup_repair_ran: bool,
}

impl AnalyticsBackfillReport {
    pub(crate) fn did_work(&self) -> bool {
        self.directions_reclassified > 0
            || self.list_ids_backfilled > 0
            || self.reply_pairs_resolved > 0
            || self.business_hours_backfilled > 0
    }
}

pub(crate) async fn incremental_analytics_backfill(state: &AppState) -> AnalyticsBackfillReport {
    use mxr_core::types::AccountAddressLookup;
    use std::sync::atomic::Ordering;

    let mut report = AnalyticsBackfillReport::default();

    if !state.refresh_account_addresses().await {
        tracing::warn!("post-sync reclassify skipped: account address cache is stale");
    } else {
        let lookup = state.account_addresses.clone();
        match state
            .store
            .reclassify_unknown_directions(|account_id, email| {
                lookup.is_account_address(account_id, email)
            })
            .await
        {
            Ok(n) => report.directions_reclassified = n,
            Err(e) => tracing::warn!("post-sync reclassify_unknown_directions: {e}"),
        }
    }
    tokio::task::yield_now().await;
    if !state
        .analytics_startup_repair_done
        .swap(true, Ordering::SeqCst)
    {
        report.startup_repair_ran = true;
        match state.store.backfill_message_list_ids().await {
            Ok(n) => report.list_ids_backfilled = n,
            Err(e) => tracing::warn!("startup backfill_message_list_ids: {e}"),
        }
        tokio::task::yield_now().await;
        match state.store.backfill_reply_pairs_from_messages().await {
            Ok(n) => {
                report.reply_pairs_resolved += n;
            }
            Err(e) => tracing::warn!("startup backfill_reply_pairs_from_messages: {e}"),
        }
        let _ = state.store.shrink_memory().await;
        crate::allocator::purge_unused();
        tokio::task::yield_now().await;
    }

    match state.store.reconcile_reply_pair_pending().await {
        Ok(n) => report.reply_pairs_resolved += n,
        Err(e) => tracing::warn!("post-sync reconcile_reply_pair_pending: {e}"),
    }
    tokio::task::yield_now().await;
    match state.store.backfill_business_hours_latency().await {
        Ok(n) => report.business_hours_backfilled = n,
        Err(e) => tracing::warn!("post-sync backfill_business_hours_latency: {e}"),
    }

    report
}

pub(crate) fn emit_operation_event(state: &AppState, event: DaemonEvent) {
    state.publish_event(::mxr_protocol::ClientKind::default(), event);
}

pub(crate) async fn export_thread(
    state: &AppState,
    thread_id: &ThreadId,
    format: &ExportFormat,
) -> HandlerResult {
    match handle_export_thread(state, thread_id, format).await {
        mxr_protocol::Response::Ok { data } => Ok(data),
        mxr_protocol::Response::Error { message, .. } => {
            Err(crate::handler::HandlerError::Message(message))
        }
    }
}

pub(crate) async fn export_search(
    state: &AppState,
    query: &str,
    account_id: Option<&AccountId>,
    format: &ExportFormat,
) -> HandlerResult {
    match handle_export_search(state, query, account_id, format).await {
        mxr_protocol::Response::Ok { data } => Ok(data),
        mxr_protocol::Response::Error { message, .. } => {
            Err(crate::handler::HandlerError::Message(message))
        }
    }
}

pub(crate) async fn get_sync_status(state: &AppState, account_id: &AccountId) -> HandlerResult {
    let sync = build_account_sync_status(state, account_id).await?;
    Ok(ResponseData::SyncStatus { sync })
}

fn search_result_items(results: Vec<SearchResult>, mode: SearchMode) -> Vec<SearchResultItem> {
    results
        .into_iter()
        .filter_map(|result| {
            Some(SearchResultItem {
                message_id: parse_message_id(&result.message_id)?,
                account_id: mxr_core::AccountId::from_uuid(
                    uuid::Uuid::parse_str(&result.account_id).ok()?,
                ),
                thread_id: mxr_core::ThreadId::from_uuid(
                    uuid::Uuid::parse_str(&result.thread_id).ok()?,
                ),
                score: result.score,
                mode,
            })
        })
        .collect()
}

fn build_execution(
    requested_mode: SearchMode,
    executed_mode: SearchMode,
    results: Vec<SearchResult>,
    total: usize,
    has_more: bool,
    next_offset: Option<usize>,
    explain_input: ExecutionExplainInput<'_>,
) -> SearchExecution {
    let explain = explain_input.include_explain.then(|| SearchExplain {
        requested_mode,
        executed_mode,
        semantic_query: explain_input.semantic_query,
        lexical_window: explain_input.lexical_window as u32,
        dense_window: explain_input.dense_window.map(|value| value as u32),
        lexical_candidates: explain_input.lexical_results.len() as u32,
        dense_candidates: explain_input.dense_results.len() as u32,
        final_results: results.len() as u32,
        rrf_k: explain_input.rrf_k.map(|value| value as u32),
        notes: explain_input.notes,
        results: build_explain_results(
            &results,
            explain_input.lexical_results,
            explain_input.dense_results,
        ),
    });

    SearchExecution {
        results,
        total,
        has_more,
        next_offset,
        executed_mode,
        explain,
        degraded: None,
    }
}

fn build_explain_results(
    final_results: &[SearchResult],
    lexical_results: &[SearchResult],
    dense_results: &[SearchResult],
) -> Vec<SearchExplainResult> {
    let lexical_lookup = rank_lookup(lexical_results);
    let dense_lookup = rank_lookup(dense_results);

    final_results
        .iter()
        .enumerate()
        .filter_map(|(index, result)| {
            let message_id = parse_message_id(&result.message_id)?;
            let lexical = lexical_lookup.get(&result.message_id);
            let dense = dense_lookup.get(&result.message_id);
            Some(SearchExplainResult {
                rank: (index + 1) as u32,
                message_id,
                final_score: result.score,
                lexical_rank: lexical.map(|entry| entry.0),
                lexical_score: lexical.map(|entry| entry.1),
                dense_rank: dense.map(|entry| entry.0),
                dense_score: dense.map(|entry| entry.1),
            })
        })
        .collect()
}

fn rank_lookup(results: &[SearchResult]) -> HashMap<String, (u32, f32)> {
    results
        .iter()
        .enumerate()
        .map(|(index, result)| {
            (
                result.message_id.clone(),
                ((index + 1) as u32, result.score),
            )
        })
        .collect()
}

#[cfg(test)]
mod sync_all_tests {
    use super::*;
    use mxr_core::types::{Account, BackendRef, ProviderKind};
    use mxr_provider_fake::FakeProvider;
    use std::sync::Arc;

    fn account(id: AccountId, name: &str, enabled: bool, sync: bool, send: bool) -> Account {
        Account {
            id,
            name: name.to_string(),
            email: format!("{}@example.com", name.to_lowercase()),
            sync_backend: sync.then(|| BackendRef {
                provider_kind: ProviderKind::Fake,
                config_key: name.to_lowercase(),
            }),
            send_backend: send.then(|| BackendRef {
                provider_kind: ProviderKind::Smtp,
                config_key: name.to_lowercase(),
            }),
            enabled,
        }
    }

    #[tokio::test]
    async fn global_sync_joins_busy_account_and_starts_other_enabled_sync_account() {
        let state = Arc::new(AppState::in_memory().await.unwrap());
        let busy_id = state.default_account_id();
        let idle_id = AccountId::from_provider_id("fake", "idle@example.com");
        let disabled_id = AccountId::from_provider_id("fake", "disabled@example.com");
        let send_only_id = AccountId::from_provider_id("smtp", "send-only@example.com");
        let missing_provider_id = AccountId::from_provider_id("fake", "missing@example.com");

        let idle = account(idle_id.clone(), "Idle", true, true, false);
        let disabled = account(disabled_id.clone(), "Disabled", false, true, false);
        let send_only = account(send_only_id.clone(), "SendOnly", true, false, true);
        let missing = account(missing_provider_id.clone(), "Missing", true, true, false);
        for account in [&idle, &disabled, &send_only, &missing] {
            state.store.insert_account(account).await.unwrap();
        }
        state.add_sync_provider_for_test(Arc::new(FakeProvider::with_demo_dataset(
            idle_id.clone(),
            0,
        )));

        let _busy_claim =
            AppState::claim_background_sync(&state, &busy_id).expect("busy account claim");
        let preview = sync_targets(&state, None).await.unwrap();
        let selected_ids = preview
            .iter()
            .map(|target| target.account_id.clone())
            .collect::<std::collections::HashSet<_>>();
        assert!(selected_ids.contains(&busy_id));
        assert!(selected_ids.contains(&idle_id));
        assert!(selected_ids.contains(&missing_provider_id));
        assert!(!selected_ids.contains(&disabled_id));
        assert!(!selected_ids.contains(&send_only_id));

        let restricted = sync_targets(&state, Some(std::slice::from_ref(&idle_id)))
            .await
            .unwrap();
        assert_eq!(restricted.len(), 1);
        assert_eq!(restricted[0].account_id, idle_id);

        let ResponseData::SyncBatch { results } = sync_all(&state, None).await.unwrap() else {
            panic!("global sync must return per-account outcomes");
        };
        let outcomes = results
            .into_iter()
            .map(|result| (result.account_id, result.result))
            .collect::<std::collections::HashMap<_, _>>();
        assert_eq!(
            outcomes.get(&busy_id),
            Some(&mxr_protocol::SyncAccountResultKind::Joined)
        );
        assert_eq!(
            outcomes.get(&idle_id),
            Some(&mxr_protocol::SyncAccountResultKind::Started)
        );
        assert_eq!(
            outcomes.get(&missing_provider_id),
            Some(&mxr_protocol::SyncAccountResultKind::Failed)
        );
        assert!(!outcomes.contains_key(&disabled_id));
        assert!(!outcomes.contains_key(&send_only_id));
    }

    #[tokio::test]
    async fn joined_sync_reports_in_progress_before_the_first_one_writes_its_status() {
        let state = Arc::new(AppState::in_memory().await.unwrap());
        let account_id = state.default_account_id();
        let claim =
            AppState::claim_background_sync(&state, &account_id).expect("first sync claims");

        let ResponseData::SyncBatch { results } =
            sync_all(&state, Some(std::slice::from_ref(&account_id)))
                .await
                .unwrap()
        else {
            panic!("sync must return per-account outcomes");
        };
        assert_eq!(
            results[0].result,
            mxr_protocol::SyncAccountResultKind::Joined
        );
        let stored = state
            .store
            .get_sync_runtime_status(&account_id)
            .await
            .unwrap();
        assert!(!stored.is_some_and(|row| row.sync_in_progress));

        let single = build_account_sync_status(&state, &account_id)
            .await
            .unwrap();
        let (_, _, all) = collect_status_snapshot(&state).await.unwrap();
        let listed = all
            .iter()
            .find(|status| status.account_id == account_id)
            .unwrap();
        assert!(single.sync_in_progress);
        assert!(listed.sync_in_progress);

        drop(claim);
        let done = build_account_sync_status(&state, &account_id)
            .await
            .unwrap();
        assert!(!done.sync_in_progress);
    }
}

fn parse_message_id(value: &str) -> Option<MessageId> {
    Some(MessageId::from_uuid(uuid::Uuid::parse_str(value).ok()?))
}

fn reciprocal_rank_fusion(
    lexical: &[SearchResult],
    dense: &[SearchResult],
    k: usize,
) -> Vec<SearchResult> {
    let mut fused = HashMap::<String, (f32, SearchResult)>::new();

    for (rank, result) in lexical.iter().enumerate() {
        let score = 1.0 / (k + rank + 1) as f32;
        fused
            .entry(result.message_id.clone())
            .and_modify(|entry| entry.0 += score)
            .or_insert_with(|| (score, result.clone()));
    }

    for (rank, result) in dense.iter().enumerate() {
        let score = 1.0 / (k + rank + 1) as f32;
        fused
            .entry(result.message_id.clone())
            .and_modify(|entry| entry.0 += score)
            .or_insert_with(|| (score, result.clone()));
    }

    let mut results = fused
        .into_iter()
        .map(|(_, (score, mut result))| {
            result.score = score;
            result
        })
        .collect::<Vec<_>>();
    results.sort_by(|left, right| right.score.total_cmp(&left.score));
    results
}

async fn sort_results(
    state: &AppState,
    mut results: Vec<SearchResult>,
    sort: SortOrder,
) -> Result<Vec<SearchResult>, String> {
    if matches!(sort, SortOrder::Relevance) || results.len() <= 1 {
        return Ok(results);
    }

    let message_ids = results
        .iter()
        .filter_map(|result| parse_message_id(&result.message_id))
        .collect::<Vec<_>>();
    let envelopes = state
        .store
        .list_envelopes_by_ids(&message_ids)
        .await
        .map_err(|e| e.to_string())?;
    let by_id = envelopes
        .into_iter()
        .map(|envelope| (envelope.id.as_str(), envelope))
        .collect::<HashMap<_, _>>();

    results.sort_by(|left, right| {
        let left_ts = by_id
            .get(&left.message_id)
            .map(|envelope| sane_search_sort_timestamp(envelope.date.timestamp()))
            .unwrap_or_default();
        let right_ts = by_id
            .get(&right.message_id)
            .map(|envelope| sane_search_sort_timestamp(envelope.date.timestamp()))
            .unwrap_or_default();
        match sort {
            SortOrder::DateDesc => right_ts
                .cmp(&left_ts)
                .then_with(|| right.message_id.cmp(&left.message_id)),
            SortOrder::DateAsc => left_ts
                .cmp(&right_ts)
                .then_with(|| left.message_id.cmp(&right.message_id)),
            SortOrder::Relevance => right.score.total_cmp(&left.score),
        }
    });
    Ok(results)
}

fn paginate_results(results: Vec<SearchResult>, offset: usize, limit: usize) -> SearchPage {
    let total = results.len();
    let has_more = total > offset.saturating_add(limit);
    SearchPage {
        total,
        has_more,
        next_offset: has_more.then_some(offset.saturating_add(limit)),
        results: results.into_iter().skip(offset).take(limit).collect(),
    }
}

fn sane_search_sort_timestamp(timestamp: i64) -> i64 {
    let cutoff = (chrono::Utc::now() + chrono::Duration::days(1)).timestamp();
    if timestamp > cutoff {
        0
    } else {
        timestamp
    }
}

#[cfg(test)]
mod tests_no_semantic {
    use super::*;
    use crate::state::AppState;

    async fn cached_list_message(state: &AppState, list_id: &str) -> MessageId {
        let account = state.store.list_accounts().await.unwrap().remove(0);
        let id = MessageId::new();
        let envelope = mxr_core::Envelope {
            id: id.clone(),
            account_id: account.id,
            provider_id: format!("list-repair-{id}"),
            thread_id: ThreadId::new(),
            message_id_header: Some(format!("<{id}@example.org>")),
            in_reply_to: None,
            references: vec![],
            from: mxr_core::Address {
                name: None,
                email: "editor@example.org".into(),
            },
            to: vec![mxr_core::Address {
                name: None,
                email: account.email,
            }],
            cc: vec![],
            bcc: vec![],
            subject: "Weekly essays".into(),
            date: chrono::Utc::now(),
            flags: mxr_core::MessageFlags::empty(),
            snippet: String::new(),
            has_attachments: false,
            size_bytes: 100,
            unsubscribe: mxr_core::UnsubscribeMethod::None,
            link_count: 0,
            body_word_count: 10,
            label_provider_ids: vec![],
            keywords: Default::default(),
        };
        state
            .store
            .upsert_envelope_with_direction(&envelope, mxr_core::MessageDirection::Inbound)
            .await
            .unwrap();
        state
            .store
            .insert_body(&mxr_core::MessageBody {
                message_id: id.clone(),
                text_plain: Some("This week's essays".into()),
                text_html: None,
                attachments: vec![],
                fetched_at: chrono::Utc::now(),
                metadata: mxr_core::MessageMetadata {
                    raw_headers: Some(format!("List-Id: Weekly <{list_id}>\r\n")),
                    ..Default::default()
                },
            })
            .await
            .unwrap();
        id
    }

    async fn make_list_cache_legacy(state: &AppState, id: &MessageId) {
        sqlx::query("UPDATE bodies SET metadata_json = json_set(metadata_json, '$.list_id', NULL, '$.future_field', 'kept') WHERE message_id = ?")
            .bind(id.as_str()).execute(state.store.writer()).await.unwrap();
        sqlx::query("UPDATE messages SET list_id = NULL WHERE id = ?")
            .bind(id.as_str())
            .execute(state.store.writer())
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn historical_list_canonicalization_is_startup_only_doctor_retries_and_new_bodies_normalize(
    ) {
        let (state, _) = AppState::in_memory_with_fake().await.unwrap();
        let id = cached_list_message(&state, "weekly.example.org").await;
        make_list_cache_legacy(&state, &id).await;
        let first = incremental_analytics_backfill(&state).await;
        assert!(first.startup_repair_ran);
        assert_eq!(first.list_ids_backfilled, 1);
        let repaired = state.store.get_body(&id).await.unwrap().unwrap();
        assert_eq!(
            repaired.metadata.list_id.as_deref(),
            Some("weekly.example.org")
        );
        let indexed: Option<String> =
            sqlx::query_scalar("SELECT list_id FROM messages WHERE id = ?")
                .bind(id.as_str())
                .fetch_one(state.store.reader())
                .await
                .unwrap();
        assert_eq!(indexed.as_deref(), Some("weekly.example.org"));

        make_list_cache_legacy(&state, &id).await;
        let second = incremental_analytics_backfill(&state).await;
        assert!(!second.startup_repair_ran);
        assert_eq!(second.list_ids_backfilled, 0);
        assert!(state
            .store
            .get_body(&id)
            .await
            .unwrap()
            .unwrap()
            .metadata
            .list_id
            .is_none());

        let ResponseData::AnalyticsRebuildSummary {
            list_ids_backfilled,
            ..
        } = rebuild_analytics(&state).await.unwrap()
        else {
            panic!("doctor summary");
        };
        assert_eq!(
            list_ids_backfilled, 1,
            "explicit doctor repair is not disabled by the startup guard"
        );
        let restored = state.store.get_body(&id).await.unwrap().unwrap();
        assert_eq!(restored.text_plain, repaired.text_plain);
        assert_eq!(restored.fetched_at, repaired.fetched_at);
        let future: String = sqlx::query_scalar(
            "SELECT json_extract(metadata_json, '$.future_field') FROM bodies WHERE message_id = ?",
        )
        .bind(id.as_str())
        .fetch_one(state.store.reader())
        .await
        .unwrap();
        assert_eq!(future, "kept");

        let later = cached_list_message(&state, "later.example.org").await;
        assert_eq!(
            state
                .store
                .get_body(&later)
                .await
                .unwrap()
                .unwrap()
                .metadata
                .list_id
                .as_deref(),
            Some("later.example.org")
        );
        let indexed: Option<String> =
            sqlx::query_scalar("SELECT list_id FROM messages WHERE id = ?")
                .bind(later.as_str())
                .fetch_one(state.store.reader())
                .await
                .unwrap();
        assert_eq!(indexed.as_deref(), Some("later.example.org"));
        let third = incremental_analytics_backfill(&state).await;
        assert!(!third.startup_repair_ran);
        assert_eq!(
            third.list_ids_backfilled, 0,
            "new body ingestion needs no historical scan"
        );
    }
}

#[cfg(all(test, feature = "semantic-local"))]
mod tests {
    use super::*;
    use crate::state::AppState;
    use mxr_core::types::SortOrder;
    use std::sync::Arc;

    #[tokio::test]
    async fn sync_now_persists_semantic_chunks_without_embeddings_when_semantic_is_disabled() {
        let state = Arc::new(AppState::in_memory().await.unwrap());
        let mut config = state.config_snapshot();
        config.search.semantic.enabled = false;
        state.set_config_for_test(config).await;

        let response = sync_now(&state, None, false).await.unwrap();
        assert!(matches!(response, ResponseData::Ack));

        let lexical_hits = state
            .search
            .search("rollback trigger", 10, 0, SortOrder::Relevance)
            .await
            .unwrap();
        assert!(!lexical_hits.results.is_empty());

        let message_id = parse_message_id(&lexical_hits.results[0].message_id).unwrap();
        let body = state.store.get_body(&message_id).await.unwrap().unwrap();
        assert!(body
            .text_plain
            .as_deref()
            .unwrap_or_default()
            .contains("Rollback trigger"));

        let counts = tokio::time::timeout(std::time::Duration::from_secs(10), async {
            loop {
                let counts = state.store.collect_record_counts().await.unwrap();
                if counts.semantic_chunks > 0 {
                    break counts;
                }
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            }
        })
        .await
        .expect("semantic chunks should be persisted in the background");
        assert!(counts.semantic_chunks > 0);
        assert_eq!(counts.semantic_embeddings, 0);
        assert!(state
            .store
            .list_semantic_profiles()
            .await
            .unwrap()
            .is_empty());
    }
}

#[cfg(test)]
mod llm_config_tests {
    use super::*;

    #[test]
    fn older_llm_config_updates_preserve_the_compose_default() {
        let current = mxr_config::LlmConfig {
            compose: Some(mxr_config::LlmComposeConfig {
                model: Some("gpt-6-luna".into()),
            }),
            ..mxr_config::LlmConfig::default()
        };
        let older_client: LlmConfigData = serde_json::from_value(serde_json::json!({
            "enabled": false,
            "base_url": "http://localhost:11434/v1",
            "model": "qwen2.5:3b-instruct",
            "api_key_env": "",
            "context_window": 8192,
            "request_timeout_secs": 120
        }))
        .unwrap();

        let saved = normalize_llm_config(older_client, &current).unwrap();
        assert_eq!(
            saved.compose.and_then(|compose| compose.model).as_deref(),
            Some("gpt-6-luna")
        );
    }
}
