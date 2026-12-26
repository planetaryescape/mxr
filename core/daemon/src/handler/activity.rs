use mxr_protocol::{
    ActivityCursor, ActivityEntry, ActivityExportFormat, ActivityFilter, ActivityStatBucket,
    ActivityStatGroupBy, ActivityTier, ClientKind, ResponseData, SavedActivityFilterEntry,
};
use mxr_store as store;
use std::sync::Arc;

use crate::activity::{current_unix_ms, OwnedEntry};
use crate::handler::HandlerError;
use crate::state::AppState;

type HandlerResult = Result<ResponseData, HandlerError>;

const INLINE_EXPORT_CAP_BYTES: usize = 1_048_576;

fn proto_tier_to_store(t: ActivityTier) -> store::Tier {
    match t {
        ActivityTier::Ephemeral => store::Tier::Ephemeral,
        ActivityTier::Standard => store::Tier::Standard,
        ActivityTier::Important => store::Tier::Important,
    }
}

fn store_tier_to_proto(s: &str) -> ActivityTier {
    match s {
        "ephemeral" => ActivityTier::Ephemeral,
        "important" => ActivityTier::Important,
        _ => ActivityTier::Standard,
    }
}

fn proto_source_to_str(c: &ClientKind) -> String {
    c.as_str().to_owned()
}

fn proto_filter_to_store(f: &ActivityFilter) -> store::ActivityFilter {
    store::ActivityFilter {
        since: f.since,
        until: f.until,
        account_id: f.account_id.clone(),
        sources: f.sources.iter().map(proto_source_to_str).collect(),
        actions: f.actions.clone(),
        action_prefix: f.action_prefix.clone(),
        target_kind: f.target_kind.clone(),
        target_id: f.target_id.clone(),
        tiers: f.tiers.iter().map(|t| t.as_str().to_owned()).collect(),
        query: f.query.clone(),
        include_redacted: f.include_redacted,
        exclude_action_prefix: None,
    }
}

const LOG_MARKER_PREFIX: &str = "activity.";

fn remote_caller() -> Option<String> {
    super::remote::captured_proof().map(|proof| proof.owner_client_id)
}

fn with_remote_caller(mut context: serde_json::Value, remote: Option<&str>) -> serde_json::Value {
    if let (Some(remote), Some(fields)) = (remote, context.as_object_mut()) {
        fields.insert("remote_client_id".into(), remote.into());
    }
    context
}

fn store_row_to_proto(r: &store::ActivityRow) -> ActivityEntry {
    let source = match r.source.as_str() {
        "human" => ClientKind::Human,
        "tui" => ClientKind::Tui,
        "script" => ClientKind::Script,
        "web" => ClientKind::Web,
        "daemon" => ClientKind::Daemon,
        "agent" => ClientKind::Agent,
        "mcp" => ClientKind::Mcp,
        "assistant" => ClientKind::Assistant,
        _ => ClientKind::Cli,
    };
    let context = r
        .context_json
        .as_deref()
        .and_then(|s| serde_json::from_str::<serde_json::Value>(s).ok());
    ActivityEntry {
        id: r.id,
        ts: r.ts,
        account_id: r.account_id.clone(),
        source,
        action: r.action.clone(),
        target_kind: r.target_kind.clone(),
        target_id: r.target_id.clone(),
        tier: store_tier_to_proto(&r.tier),
        context,
        redacted: r.redacted,
        mutation_id: None,
        about: None,
    }
}

async fn attach_mail_names(state: &AppState, entries: &mut [ActivityEntry]) -> sqlx::Result<()> {
    let ids_of = |kind: &str| -> Vec<String> {
        entries
            .iter()
            .filter(|entry| !entry.redacted && entry.target_kind.as_deref() == Some(kind))
            .filter_map(|entry| entry.target_id.clone())
            .collect()
    };
    let names = state
        .store
        .mail_names(&store::MailNameTargets {
            messages: ids_of("message"),
            threads: ids_of("thread"),
            drafts: ids_of("draft"),
            senders: ids_of("sender"),
        })
        .await?;
    for entry in entries.iter_mut().filter(|entry| !entry.redacted) {
        let Some(name) = entry.target_id.as_deref().and_then(|id| names.get(id)) else {
            continue;
        };
        let touched = entry
            .context
            .as_ref()
            .and_then(|context| context.get("target_ids")?.as_array())
            .map_or(1, Vec::len);
        entry.about = Some(match touched {
            0 | 1 => name.clone(),
            touched => format!("{name} and {} more", touched - 1),
        });
    }
    let changed: std::collections::HashMap<String, String> = entries
        .iter()
        .filter(|entry| entry.target_kind.as_deref() != Some("mutation"))
        .filter_map(|entry| {
            Some((
                recorded_mutation_id(entry)?.to_string(),
                entry.about.clone()?,
            ))
        })
        .collect();
    for undo in entries
        .iter_mut()
        .filter(|entry| !entry.redacted && entry.target_kind.as_deref() == Some("mutation"))
    {
        undo.about = undo
            .target_id
            .as_ref()
            .and_then(|id| changed.get(id))
            .cloned();
    }
    Ok(())
}

async fn attach_live_undo(state: &AppState, entries: &mut [ActivityEntry]) -> sqlx::Result<()> {
    let recorded: Vec<String> = entries
        .iter()
        .filter_map(recorded_mutation_id)
        .map(str::to_owned)
        .collect();
    let live = state
        .store
        .live_undo_ids(&recorded, chrono::Utc::now().timestamp())
        .await?;
    for entry in entries.iter_mut() {
        entry.mutation_id = recorded_mutation_id(entry)
            .filter(|id| live.contains(*id))
            .map(str::to_owned);
    }
    Ok(())
}

fn recorded_mutation_id(entry: &ActivityEntry) -> Option<&str> {
    entry.context.as_ref()?.get("mutation_id")?.as_str()
}

pub(super) async fn list_activity(
    state: &Arc<AppState>,
    filter: &ActivityFilter,
    limit: u32,
    cursor: Option<ActivityCursor>,
) -> HandlerResult {
    let store_filter = proto_filter_to_store(filter);
    let store_cursor = cursor.map(|c| store::ActivityCursor { ts: c.ts, id: c.id });
    let page = state
        .store
        .list_activity(&store_filter, limit, store_cursor)
        .await?;
    let mut entries: Vec<ActivityEntry> = page.rows.iter().map(store_row_to_proto).collect();
    attach_live_undo(state, &mut entries).await?;
    attach_mail_names(state, &mut entries).await?;
    let next_cursor = page
        .next_cursor
        .map(|c| ActivityCursor { ts: c.ts, id: c.id });
    Ok(ResponseData::ActivityEntries {
        entries,
        next_cursor,
    })
}

pub(super) async fn count_activity(
    state: &Arc<AppState>,
    filter: &ActivityFilter,
) -> HandlerResult {
    let store_filter = proto_filter_to_store(filter);
    let count = state.store.count_activity(&store_filter).await?;
    Ok(ResponseData::ActivityCount { count })
}

pub(super) async fn activity_stats(
    state: &Arc<AppState>,
    since: i64,
    until: i64,
    group_by: ActivityStatGroupBy,
) -> HandlerResult {
    let pairs = match group_by {
        ActivityStatGroupBy::Action => state.store.activity_stats_by_action(since, until).await,
        ActivityStatGroupBy::Day => state.store.activity_stats_by_day(since, until).await,
        ActivityStatGroupBy::Source => state.store.activity_stats_by_source(since, until).await,
        ActivityStatGroupBy::TargetKind => {
            state
                .store
                .activity_stats_by_target_kind(since, until)
                .await
        }
        ActivityStatGroupBy::Hour => state.store.activity_stats_by_hour(since, until).await,
    }?;
    let buckets = pairs
        .into_iter()
        .map(|(key, count)| ActivityStatBucket { key, count })
        .collect();
    Ok(ResponseData::ActivityStatBuckets { buckets })
}

pub(super) async fn export_activity(
    state: &Arc<AppState>,
    filter: &ActivityFilter,
    format: ActivityExportFormat,
    path: Option<String>,
) -> HandlerResult {
    let store_filter = proto_filter_to_store(filter);
    let mut all_rows: Vec<store::ActivityRow> = Vec::new();
    let mut cursor: Option<store::ActivityCursor> = None;
    loop {
        let page = state
            .store
            .list_activity(&store_filter, 1000, cursor)
            .await?;
        let next = page.next_cursor;
        all_rows.extend(page.rows);
        match next {
            Some(c) => cursor = Some(c),
            None => break,
        }
    }
    let entries: Vec<ActivityEntry> = all_rows.iter().map(store_row_to_proto).collect();
    let count = entries.len() as i64;

    let body = match format {
        ActivityExportFormat::Json => serde_json::to_string_pretty(&entries)?,
        ActivityExportFormat::Ndjson => {
            let mut s = String::new();
            for e in &entries {
                let line = serde_json::to_string(e)?;
                s.push_str(&line);
                s.push('\n');
            }
            s
        }
        ActivityExportFormat::Csv => render_csv(&entries),
    };
    let size_bytes = body.len() as u64;

    state.activity.record(OwnedEntry {
        ts: current_unix_ms(),
        account_id: None,
        source: ClientKind::Daemon,
        action: "activity.exported".into(),
        target_kind: None,
        target_id: None,
        tier: store::Tier::Important,
        context: Some(serde_json::json!({
            "format": format_to_str(format),
            "count": count,
            "path": path,
        })),
    });

    match path {
        Some(p) => {
            let tmp = format!("{p}.tmp");
            std::fs::write(&tmp, &body).map_err(|e| format!("write {p}.tmp: {e}"))?;
            std::fs::rename(&tmp, &p).map_err(|e| format!("rename {p}: {e}"))?;
            Ok(ResponseData::ActivityExportResult {
                format,
                count,
                size_bytes,
                body: None,
                path: Some(p),
            })
        }
        None if (body.len() <= INLINE_EXPORT_CAP_BYTES) => Ok(ResponseData::ActivityExportResult {
            format,
            count,
            size_bytes,
            body: Some(body),
            path: None,
        }),
        None => Err(format!(
            "inline export too large ({size_bytes} bytes); pass `path` to write to file"
        )
        .into()),
    }
}

fn format_to_str(f: ActivityExportFormat) -> &'static str {
    match f {
        ActivityExportFormat::Csv => "csv",
        ActivityExportFormat::Json => "json",
        ActivityExportFormat::Ndjson => "ndjson",
    }
}

/// Minimal RFC 4180 CSV writer. We use an inline writer (not the `csv`
/// crate) to avoid pulling another dep. The columns are stable and
/// documented in `docs/activity-log.md`.
fn render_csv(entries: &[ActivityEntry]) -> String {
    let mut s = String::with_capacity(64 * entries.len() + 256);
    s.push_str("id,ts,account_id,source,action,target_kind,target_id,tier,context_json,redacted\n");
    for e in entries {
        push_csv_i64(&mut s, e.id);
        s.push(',');
        push_csv_i64(&mut s, e.ts);
        s.push(',');
        push_csv_opt(&mut s, e.account_id.as_deref());
        s.push(',');
        push_csv_str(&mut s, e.source.as_str());
        s.push(',');
        push_csv_str(&mut s, &e.action);
        s.push(',');
        push_csv_opt(&mut s, e.target_kind.as_deref());
        s.push(',');
        push_csv_opt(&mut s, e.target_id.as_deref());
        s.push(',');
        push_csv_str(&mut s, e.tier.as_str());
        s.push(',');
        if let Some(v) = &e.context {
            let serialized = serde_json::to_string(v).unwrap_or_default();
            push_csv_str(&mut s, &serialized);
        }
        s.push(',');
        s.push_str(if e.redacted { "1" } else { "0" });
        s.push('\n');
    }
    s
}

fn push_csv_i64(out: &mut String, v: i64) {
    out.push_str(&v.to_string());
}

fn push_csv_opt(out: &mut String, v: Option<&str>) {
    if let Some(s) = v {
        push_csv_str(out, s);
    }
}

fn push_csv_str(out: &mut String, v: &str) {
    let needs_quote = v.contains(',') || v.contains('"') || v.contains('\n');
    if !needs_quote {
        out.push_str(v);
        return;
    }
    out.push('"');
    for ch in v.chars() {
        if ch == '"' {
            out.push_str("\"\"");
        } else {
            out.push(ch);
        }
    }
    out.push('"');
}

pub(super) async fn redact_activity(
    state: &Arc<AppState>,
    ids: &[i64],
    filter: Option<&ActivityFilter>,
    dry_run: bool,
) -> HandlerResult {
    if ids.is_empty() && filter.is_none() {
        return Err(HandlerError::InvalidRequest(
            "redact requires `ids` or `filter`".into(),
        ));
    }
    if !ids.is_empty() && filter.is_some() {
        return Err(HandlerError::InvalidRequest(
            "redact takes `ids` OR `filter`, not both".into(),
        ));
    }
    let remote = remote_caller();
    let protected = remote.as_ref().map(|_| LOG_MARKER_PREFIX);
    let store_filter = filter.map(|filter| store::ActivityFilter {
        exclude_action_prefix: protected.map(str::to_owned),
        ..proto_filter_to_store(filter)
    });

    if dry_run {
        let count = match &store_filter {
            Some(store_filter) => state.store.count_activity(store_filter).await?,
            None if protected.is_some() => state.store.count_activity_ids(ids, protected).await?,
            None => ids.len() as i64,
        };
        return Ok(ResponseData::ActivityAffected {
            count,
            dry_run: true,
        });
    }

    let (count, by) = match &store_filter {
        Some(store_filter) => (
            state.store.redact_activity_by_filter(store_filter).await? as i64,
            "filter",
        ),
        None => (
            state.store.redact_activity_by_ids(ids, protected).await? as i64,
            "ids",
        ),
    };

    let entry = OwnedEntry {
        ts: current_unix_ms(),
        account_id: None,
        source: ClientKind::Daemon,
        action: "activity.redacted".into(),
        target_kind: None,
        target_id: None,
        tier: store::Tier::Important,
        context: Some(with_remote_caller(
            serde_json::json!({ "count": count, "by": by }),
            remote.as_deref(),
        )),
    };
    if remote.is_some() {
        state.activity.record_forced(entry);
    } else {
        state.activity.record(entry);
    }

    Ok(ResponseData::ActivityAffected {
        count,
        dry_run: false,
    })
}

pub(super) async fn prune_activity(
    state: &Arc<AppState>,
    before_ts: i64,
    tier: Option<ActivityTier>,
    dry_run: bool,
) -> HandlerResult {
    if dry_run {
        let mut store_filter = store::ActivityFilter {
            until: Some(before_ts),
            include_redacted: true,
            ..Default::default()
        };
        if let Some(t) = tier {
            store_filter.tiers = vec![proto_tier_to_store(t).as_str().to_owned()];
        }
        let count = state.store.count_activity(&store_filter).await?;
        return Ok(ResponseData::ActivityAffected {
            count,
            dry_run: true,
        });
    }

    let store_tier = tier.map(proto_tier_to_store);
    let deleted = state
        .store
        .prune_activity_before(before_ts, store_tier)
        .await?;

    state.activity.record(OwnedEntry {
        ts: current_unix_ms(),
        account_id: None,
        source: ClientKind::Daemon,
        action: "activity.pruned".into(),
        target_kind: None,
        target_id: None,
        tier: store::Tier::Important,
        context: Some(serde_json::json!({
            "before_ts": before_ts,
            "tier": tier.map(|t| t.as_str()),
            "deleted": deleted,
        })),
    });

    Ok(ResponseData::ActivityAffected {
        count: deleted as i64,
        dry_run: false,
    })
}

pub(super) async fn pause_activity(state: &Arc<AppState>, until_ts: Option<i64>) -> HandlerResult {
    state.activity.pause(until_ts);
    state.activity.record_forced(OwnedEntry {
        ts: current_unix_ms(),
        account_id: None,
        source: ClientKind::Daemon,
        action: "activity.paused".into(),
        target_kind: None,
        target_id: None,
        tier: store::Tier::Important,
        context: Some(with_remote_caller(
            serde_json::json!({
                "until": until_ts,
                "reason": "user_command",
            }),
            remote_caller().as_deref(),
        )),
    });
    Ok(ResponseData::Acknowledged)
}

fn store_saved_to_proto(s: &store::SavedActivityFilter) -> SavedActivityFilterEntry {
    let filter: ActivityFilter = serde_json::from_str(&s.filter_json).unwrap_or_default();
    SavedActivityFilterEntry {
        slug: s.slug.clone(),
        name: s.name.clone(),
        filter,
        created_at: s.created_at,
        updated_at: s.updated_at,
        last_used_at: s.last_used_at,
    }
}

pub(super) async fn list_saved_filters(state: &Arc<AppState>) -> HandlerResult {
    let rows = state.store.list_saved_activity_filters().await?;
    let entries = rows.iter().map(store_saved_to_proto).collect();
    Ok(ResponseData::SavedActivityFilters { entries })
}

pub(super) async fn get_saved_filter(state: &Arc<AppState>, slug: &str) -> HandlerResult {
    let row = state.store.get_saved_activity_filter(slug).await?;
    let entry = row.as_ref().map(store_saved_to_proto);
    if entry.is_some() {
        let _ = state.store.mark_saved_activity_filter_used(slug).await;
    }
    Ok(ResponseData::SavedActivityFilterDetail { entry })
}

pub(super) async fn upsert_saved_filter(
    state: &Arc<AppState>,
    slug: &str,
    name: &str,
    filter: &ActivityFilter,
) -> HandlerResult {
    if slug.is_empty() {
        return Err("saved filter slug must not be empty".into());
    }
    let filter_json = serde_json::to_string(filter)?;
    state
        .store
        .upsert_saved_activity_filter(slug, name, &filter_json)
        .await?;
    Ok(ResponseData::Acknowledged)
}

pub(super) async fn delete_saved_filter(state: &Arc<AppState>, slug: &str) -> HandlerResult {
    let n = state.store.delete_saved_activity_filter(slug).await?;
    Ok(ResponseData::ActivityAffected {
        count: n as i64,
        dry_run: false,
    })
}

pub(super) async fn resume_activity(state: &Arc<AppState>) -> HandlerResult {
    state.activity.resume();
    state.activity.record_forced(OwnedEntry {
        ts: current_unix_ms(),
        account_id: None,
        source: ClientKind::Daemon,
        action: "activity.resumed".into(),
        target_kind: None,
        target_id: None,
        tier: store::Tier::Important,
        context: Some(with_remote_caller(
            serde_json::json!({
                "auto": false,
                "reason": "user_command",
            }),
            remote_caller().as_deref(),
        )),
    });
    Ok(ResponseData::Acknowledged)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::AppState;

    async fn state() -> Arc<AppState> {
        Arc::new(AppState::in_memory_without_accounts().await.unwrap())
    }

    fn empty_filter() -> ActivityFilter {
        ActivityFilter::default()
    }

    #[tokio::test]
    async fn activity_config_disabled_blocks_dispatch_and_direct_and_forced_markers() {
        let config = toml::from_str("[activity]\nenabled = false\n").unwrap();
        let (s, _) = AppState::in_memory_with_fake_config(config).await.unwrap();
        let s = Arc::new(s);
        assert!(!s.activity.is_enabled());
        let request = mxr_protocol::IpcMessage {
            expected_workspace: None,
            id: 1,
            source: ClientKind::Cli,
            payload: mxr_protocol::IpcPayload::Request(mxr_protocol::Request::CreateSavedSearch {
                name: "private".into(),
                query: "secret query".into(),
                account_id: None,
                search_mode: mxr_core::SearchMode::Lexical,
            }),
        };
        let response = crate::handler::handle_request(&s, &request).await;
        assert!(
            matches!(
                response.payload,
                mxr_protocol::IpcPayload::Response(mxr_protocol::Response::Ok { .. })
            ),
            "{response:?}"
        );
        pause_activity(&s, None).await.unwrap();
        resume_activity(&s).await.unwrap();
        export_activity(&s, &empty_filter(), ActivityExportFormat::Json, None)
            .await
            .unwrap();
        prune_activity(&s, 0, None, false).await.unwrap();
        redact_activity(&s, &[1], None, false).await.unwrap();
        crate::activity::settle(&s.activity).await;
        assert_eq!(
            s.store
                .count_activity(&store::ActivityFilter::default())
                .await
                .unwrap(),
            0
        );
    }

    #[tokio::test]
    async fn activity_privacy_search_config_is_used_by_dispatch() {
        let config = toml::from_str("[activity]\ntrack_search_queries = false\n").unwrap();
        let (s, _) = AppState::in_memory_with_fake_config(config).await.unwrap();
        let s = Arc::new(s);
        let request = mxr_protocol::IpcMessage {
            expected_workspace: None,
            id: 1,
            source: ClientKind::Cli,
            payload: mxr_protocol::IpcPayload::Request(mxr_protocol::Request::CreateSavedSearch {
                name: "My search".into(),
                query: "PRIVATE_QUERY".into(),
                account_id: None,
                search_mode: mxr_core::SearchMode::Lexical,
            }),
        };
        let response = crate::handler::handle_request(&s, &request).await;
        assert!(
            matches!(
                response.payload,
                mxr_protocol::IpcPayload::Response(mxr_protocol::Response::Ok { .. })
            ),
            "{response:?}"
        );
        crate::activity::settle(&s.activity).await;
        let page = s
            .store
            .list_activity(&store::ActivityFilter::default(), 10, None)
            .await
            .unwrap();
        assert_eq!(page.rows.len(), 1);
        let context: serde_json::Value =
            serde_json::from_str(page.rows[0].context_json.as_deref().unwrap()).unwrap();
        assert_eq!(context, serde_json::json!({"name": "My search"}));
        assert_eq!(page.rows[0].source, "cli");
    }

    #[tokio::test]
    async fn activity_privacy_env_kill_overrides_enabled_config_in_subprocess() {
        const CHILD: &str = "MXR_TEST_ACTIVITY_PRIVACY_CHILD";
        if std::env::var_os(CHILD).is_none() {
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "handler::activity::tests::activity_privacy_env_kill_overrides_enabled_config_in_subprocess", "--nocapture"])
                .env(CHILD, "1")
                .env("MXR_ACTIVITY", "off")
                .output().unwrap();
            assert!(
                output.status.success(),
                "{}\n{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            return;
        }
        let config = toml::from_str("[activity]\nenabled = true\n").unwrap();
        let s = Arc::new(
            AppState::in_memory_without_accounts_with_config(config)
                .await
                .unwrap(),
        );
        assert!(!s.activity.is_enabled());
        pause_activity(&s, None).await.unwrap();
        resume_activity(&s).await.unwrap();
        export_activity(&s, &empty_filter(), ActivityExportFormat::Json, None)
            .await
            .unwrap();
        crate::activity::settle(&s.activity).await;
        assert_eq!(
            s.store
                .count_activity(&store::ActivityFilter::default())
                .await
                .unwrap(),
            0
        );
    }

    #[tokio::test]
    async fn activity_privacy_independent_flags_cover_direct_and_forced_nested_metadata() {
        for flag in [
            None,
            Some("track_subjects"),
            Some("track_search_queries"),
            Some("track_recipient_handles"),
            Some("track_link_clicks"),
        ] {
            let mut config = mxr_config::MxrConfig::default();
            config.activity.track_link_clicks = true;
            match flag {
                Some("track_subjects") => config.activity.track_subjects = false,
                Some("track_search_queries") => config.activity.track_search_queries = false,
                Some("track_recipient_handles") => config.activity.track_recipient_handles = false,
                Some("track_link_clicks") => config.activity.track_link_clicks = false,
                None => {}
                Some(other) => panic!("unknown test flag {other}"),
            }
            let s = Arc::new(
                AppState::in_memory_without_accounts_with_config(config)
                    .await
                    .unwrap(),
            );
            let nested = serde_json::json!({"items": [{
                "subject": "PRIVATE_SUBJECT", "query": "PRIVATE_QUERY", "email": "PRIVATE_EMAIL",
                "recipients": [{"name": "PRIVATE_NAME", "email": "PRIVATE_EMAIL"}],
                "url": "https://private.example", "count": 2
            }], "name": "Rule name", "to": "Folder", "to_count": 2, "target_ids": ["m_1"]});
            for forced in [false, true] {
                let e = OwnedEntry {
                    ts: current_unix_ms(),
                    account_id: None,
                    source: ClientKind::Daemon,
                    action: "rule.update".into(),
                    target_kind: Some("rule".into()),
                    target_id: Some("rule_1".into()),
                    tier: store::Tier::Important,
                    context: Some(nested.clone()),
                };
                if forced {
                    s.activity.record_forced(e);
                } else {
                    s.activity.record(e);
                }
            }
            let sender = OwnedEntry {
                ts: current_unix_ms(),
                account_id: None,
                source: ClientKind::Cli,
                action: "sender.kind".into(),
                target_kind: Some("sender".into()),
                target_id: Some("PRIVATE_EMAIL".into()),
                tier: store::Tier::Important,
                context: Some(serde_json::json!({"kind": "newsletter"})),
            };
            s.activity.record(sender);
            let link = OwnedEntry {
                ts: current_unix_ms(),
                account_id: None,
                source: ClientKind::Web,
                action: "link.click".into(),
                target_kind: Some("link".into()),
                target_id: Some("https://private.example".into()),
                tier: store::Tier::Standard,
                context: Some(serde_json::json!({"url": "https://private.example"})),
            };
            s.activity.record(link.clone());
            s.activity.record_forced(link);
            crate::activity::settle(&s.activity).await;
            let page = s
                .store
                .list_activity(&store::ActivityFilter::default(), 20, None)
                .await
                .unwrap();
            let rules: Vec<_> = page
                .rows
                .iter()
                .filter(|r| r.action == "rule.update")
                .collect();
            assert_eq!(rules.len(), 2);
            for row in rules {
                assert_eq!(row.target_kind.as_deref(), Some("rule"));
                assert_eq!(row.target_id.as_deref(), Some("rule_1"));
                let ctx: serde_json::Value =
                    serde_json::from_str(row.context_json.as_deref().unwrap()).unwrap();
                assert_eq!(ctx["name"], "Rule name");
                assert_eq!(ctx["to"], "Folder");
                assert_eq!(ctx["to_count"], 2);
                assert_eq!(ctx["target_ids"], serde_json::json!(["m_1"]));
                assert_eq!(ctx["items"][0]["count"], 2);
                for (key, setting) in [
                    ("subject", "track_subjects"),
                    ("query", "track_search_queries"),
                    ("email", "track_recipient_handles"),
                    ("recipients", "track_recipient_handles"),
                    ("url", "track_link_clicks"),
                ] {
                    assert_eq!(
                        ctx["items"][0].get(key).is_some(),
                        flag != Some(setting),
                        "{flag:?}: {key}: {ctx}"
                    );
                }
            }
            let sender = page
                .rows
                .iter()
                .find(|r| r.action == "sender.kind")
                .unwrap();
            assert_eq!(
                sender.target_id.is_some(),
                flag != Some("track_recipient_handles")
            );
            assert_eq!(
                page.rows
                    .iter()
                    .filter(|r| r.action == "link.click")
                    .count(),
                if flag == Some("track_link_clicks") {
                    0
                } else {
                    2
                }
            );
        }
    }

    #[tokio::test]
    async fn list_includes_records_from_recorder_path() {
        let s = state().await;
        s.activity.record(OwnedEntry {
            ts: 1_000,
            account_id: None,
            source: ClientKind::Tui,
            action: "mail.archive".into(),
            target_kind: Some("thread".into()),
            target_id: Some("thr_1".into()),
            tier: store::Tier::Important,
            context: None,
        });
        crate::activity::settle(&s.activity).await;

        let resp = list_activity(&s, &empty_filter(), 50, None).await.unwrap();
        match resp {
            ResponseData::ActivityEntries { entries, .. } => {
                assert_eq!(entries.len(), 1);
                assert_eq!(entries[0].action, "mail.archive");
                assert!(matches!(entries[0].source, ClientKind::Tui));
                assert!(matches!(entries[0].tier, ActivityTier::Important));
            }
            other => panic!("wrong shape: {other:?}"),
        }
    }

    #[tokio::test]
    async fn each_entry_names_its_mail_and_an_undo_names_what_it_reversed() {
        let s = state().await;
        let account = crate::test_fixtures::test_account();
        s.store.insert_account(&account).await.unwrap();
        let mut message = crate::test_fixtures::TestEnvelopeBuilder::new()
            .account_id(account.id.clone())
            .build();
        message.subject = "Lease renewal".into();
        message.from.name = Some("Sam Okafor".into());
        s.store.upsert_envelope(&message).await.unwrap();
        let id = message.id.as_str().clone();

        let recorded = |ts, kind: &str, target: &str, context| {
            store_row_to_proto(&store::ActivityRow {
                id: ts,
                ts,
                account_id: None,
                source: "web".into(),
                action: "mail.archive".into(),
                target_kind: Some(kind.into()),
                target_id: Some(target.into()),
                tier: store::Tier::Important.as_str().into(),
                context_json: Some(serde_json::Value::to_string(&context)),
                redacted: false,
            })
        };
        let archived = recorded(
            1,
            "message",
            &id,
            serde_json::json!({ "target_ids": [id, "b", "c"], "mutation_id": "change-1" }),
        );
        let mut erased = archived.clone();
        erased.redacted = true;
        let undone = recorded(
            2,
            "mutation",
            "change-1",
            serde_json::json!({ "kind": "undo" }),
        );
        let gone = recorded(3, "message", "deleted", serde_json::json!({}));
        let mut entries = vec![archived, erased, undone, gone];

        attach_mail_names(&s, &mut entries).await.unwrap();

        let about: Vec<Option<&str>> = entries.iter().map(|entry| entry.about.as_deref()).collect();
        let named = Some("Lease renewal, Sam Okafor and 2 more");
        assert_eq!(about, [named, None, named, None]);
    }

    #[tokio::test]
    async fn redact_without_exactly_one_selection_is_an_invalid_request() {
        let s = state().await;
        let filter = ActivityFilter::default();
        for (ids, filter) in [(&[][..], None), (&[1][..], Some(&filter))] {
            let error = redact_activity(&s, ids, filter, true).await.unwrap_err();
            assert!(matches!(error, HandlerError::InvalidRequest(_)));
        }
    }

    #[tokio::test]
    async fn dry_run_redact_does_not_mutate() {
        let s = state().await;
        s.store
            .record_activity(store::ActivityInsert {
                ts: 1_000,
                account_id: None,
                source: "tui",
                action: "mail.archive",
                target_kind: Some("thread"),
                target_id: Some("thr_1"),
                tier: store::Tier::Important,
                context: None,
            })
            .await
            .unwrap();

        let resp = redact_activity(&s, &[1], None, true).await.unwrap();
        match resp {
            ResponseData::ActivityAffected { count, dry_run } => {
                assert_eq!(count, 1);
                assert!(dry_run);
            }
            other => panic!("wrong shape: {other:?}"),
        }
        let page = s
            .store
            .list_activity(&store::ActivityFilter::default(), 10, None)
            .await
            .unwrap();
        assert_eq!(page.rows.len(), 1);
        assert!(!page.rows[0].redacted);
    }
}
