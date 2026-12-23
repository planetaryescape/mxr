use crate::cli::OutputFormat;
use crate::commands::daemon_response_error;
use crate::commands::diagnostics::{client_local_metadata, selected_target_metadata};
use crate::commands::progress::{format_thousands, request_with_progress, ProgressPrinter};
use crate::ipc_client::IpcClient;
use crate::output::resolve_format;
use mxr_protocol::{
    AccountSyncStatus, DaemonHealthClass, DoctorDataStats, DoctorFindingInputs, DoctorReport,
    EventLogEntry, FeatureHealth, FeatureHealthReport, Request, Response, ResponseData,
    SyncDurationTrend,
};
use mxr_store::Store;
use mxr_transport::Connector as _;

pub struct DoctorRunOptions {
    pub reindex: bool,
    pub reindex_semantic: bool,
    pub backfill_semantic: bool,
    pub check: bool,
    pub semantic_status: bool,
    pub verbose: bool,
    pub index_stats: bool,
    pub store_stats: bool,
    pub rebuild_analytics: bool,
    pub refresh_contacts: bool,
    pub recompute_link_counts: bool,
    pub compact: bool,
    pub dry_run: bool,
    pub format: Option<OutputFormat>,
}

pub async fn run(options: DoctorRunOptions, host: &dyn crate::DaemonHost) -> anyhow::Result<()> {
    let fmt = resolve_format(options.format);
    let json_mode = matches!(fmt, OutputFormat::Json | OutputFormat::Jsonl);
    let (selected_target, remote_target) = selected_target_metadata()?;

    if options.reindex && remote_target {
        anyhow::bail!("`mxr doctor --reindex` only supports the local default profile. Run it on the daemon host with `MXR_DAEMON_ADDR` unset and the intended `MXR_INSTANCE` or `MXR_CONFIG_DIR`/`MXR_DATA_DIR` settings.");
    }

    if !remote_target
        && (options.rebuild_analytics
            || options.refresh_contacts
            || options.recompute_link_counts
            || options.compact
            || options.semantic_status
            || options.reindex_semantic
            || options.backfill_semantic)
    {
        crate::server::ensure_daemon_running().await?;
    }

    if options.recompute_link_counts {
        let mut client = IpcClient::connect().await?;
        let started_at = std::time::Instant::now();
        let response = client.request(Request::RecomputeLinkCounts).await?;
        let elapsed = started_at.elapsed();
        match response {
            Response::Ok {
                data: ResponseData::Ack,
            } => {
                println!(
                    "Recomputed link counts across all messages ({:.1}s).",
                    elapsed.as_secs_f64()
                );
            }
            Response::Error { message, kind, .. } => {
                return Err(daemon_response_error(
                    format!("recompute-link-counts failed: {message}"),
                    kind,
                ));
            }
            other => anyhow::bail!("unexpected response: {other:?}"),
        }
    }

    if options.rebuild_analytics {
        let mut client = IpcClient::connect().await?;
        let progress = ProgressPrinter::new(json_mode);
        let on_event = progress.event_callback();
        let started_at = std::time::Instant::now();
        let response = client
            .request_with_events(Request::RebuildAnalytics, on_event)
            .await?;
        let duration = started_at.elapsed();
        progress.finish();
        match response {
            Response::Ok {
                data:
                    ResponseData::AnalyticsRebuildSummary {
                        directions_reclassified,
                        list_ids_backfilled,
                        reply_pairs_resolved,
                        business_hours_backfilled,
                        contacts_rows,
                    },
            } => {
                let backfilled_total = directions_reclassified
                    + list_ids_backfilled
                    + reply_pairs_resolved
                    + business_hours_backfilled;
                let healthy = backfilled_total == 0;
                let status = if healthy { "healthy" } else { "rebuilt" };
                match fmt {
                    OutputFormat::Json | OutputFormat::Jsonl => {
                        let value = serde_json::json!({
                            "status": status,
                            "duration_ms": duration.as_millis() as u64,
                            "backfilled_total": backfilled_total,
                            "directions_reclassified": directions_reclassified,
                            "list_ids_backfilled": list_ids_backfilled,
                            "reply_pairs_resolved": reply_pairs_resolved,
                            "business_hours_backfilled": business_hours_backfilled,
                            "contacts_rows": contacts_rows,
                        });
                        println!("{}", serde_json::to_string_pretty(&value)?);
                    }
                    _ => {
                        let summary = if healthy {
                            format!(
                                "Analytics rebuild complete: already healthy, nothing to backfill ({}).",
                                format_duration(duration)
                            )
                        } else {
                            format!(
                                "Analytics rebuild complete: backfilled {} item(s) ({}).",
                                backfilled_total,
                                format_duration(duration)
                            )
                        };
                        println!("{summary}");
                        print_rebuild_row(
                            "directions reclassified",
                            directions_reclassified,
                            "all messages already classified",
                        );
                        print_rebuild_row(
                            "list_ids backfilled    ",
                            list_ids_backfilled,
                            "all messages already tagged",
                        );
                        print_rebuild_row(
                            "reply pairs resolved   ",
                            reply_pairs_resolved,
                            "no pending pairs",
                        );
                        print_rebuild_row(
                            "business-hours backfill",
                            business_hours_backfilled,
                            "all latencies computed",
                        );
                        println!(
                            "  contacts rows refreshed: {:>7}  ↻ total in materialized view",
                            format_thousands(contacts_rows)
                        );
                    }
                }
            }
            Response::Error { message, kind, .. } => {
                return Err(daemon_response_error(message, kind))
            }
            other => anyhow::bail!("Unexpected response: {other:?}"),
        }
        return Ok(());
    }

    if options.compact {
        let mut client = IpcClient::connect().await?;
        let report = match client
            .request(Request::CompactStore {
                dry_run: options.dry_run,
            })
            .await?
        {
            Response::Ok {
                data: ResponseData::StoreCompaction { report },
            } => report,
            Response::Error { message, kind, .. } => {
                return Err(daemon_response_error(message, kind))
            }
            other => anyhow::bail!("Unexpected response: {other:?}"),
        };
        if json_mode {
            println!("{}", serde_json::to_string_pretty(&report)?);
        } else {
            print!("{}", compaction_text(&report));
        }
        return Ok(());
    }

    if options.refresh_contacts {
        let mut client = IpcClient::connect().await?;
        match client.request(Request::RefreshContacts).await? {
            Response::Ok {
                data: ResponseData::RefreshedContacts { rows },
            } => {
                println!("Refreshed {rows} contact rows.");
            }
            Response::Error { message, kind, .. } => {
                return Err(daemon_response_error(message, kind))
            }
            other => anyhow::bail!("Unexpected response: {other:?}"),
        }
        return Ok(());
    }

    if options.semantic_status || options.reindex_semantic || options.backfill_semantic {
        let mut client = IpcClient::connect().await?;
        let response = if options.backfill_semantic {
            request_with_progress(
                &mut client,
                json_mode,
                "Backfilling embeddings",
                Request::BackfillSemantic,
            )
            .await?
        } else if options.reindex_semantic {
            request_with_progress(
                &mut client,
                json_mode,
                "Embedding messages",
                Request::ReindexSemantic { force: false },
            )
            .await?
        } else {
            client.request(Request::GetSemanticStatus).await?
        };
        match response {
            Response::Ok {
                data: ResponseData::SemanticStatus { snapshot },
            } => match fmt {
                OutputFormat::Json => println!("{}", serde_json::to_string_pretty(&snapshot)?),
                OutputFormat::Jsonl => println!("{}", serde_json::to_string(&snapshot)?),
                _ => {
                    println!(
                        "enabled={} active_profile={}",
                        snapshot.enabled,
                        snapshot.active_profile.as_str()
                    );
                    for profile in snapshot.profiles {
                        println!(
                            "{} status={:?} dims={} indexed_at={}",
                            profile.profile.as_str(),
                            profile.status,
                            profile.dimensions,
                            profile
                                .last_indexed_at
                                .map_or_else(|| "-".into(), |v| v.to_rfc3339())
                        );
                    }
                }
            },
            Response::Error { message, kind, .. } => {
                return Err(daemon_response_error(message, kind))
            }
            _ => anyhow::bail!("Unexpected response"),
        }
        if options.semantic_status && !options.reindex {
            return Ok(());
        }
    }

    let report = collect_selected_report(remote_target, host).await?;

    if options.check {
        print_report_with_context(
            &report,
            fmt,
            options.verbose,
            remote_target,
            &selected_target,
        )?;
        if report.healthy {
            return Ok(());
        }
        anyhow::bail!("mxr health check failed");
    }

    if options.index_stats {
        let stats = serde_json::json!({
            "path": report.index_path,
            "exists": report.index_exists,
            "size_bytes": report.index_size_bytes,
            "index_lock_held": report.index_lock_held,
            "index_lock_error": report.index_lock_error,
        });
        print_contextual_json(stats, fmt, remote_target, &selected_target)?;
        return Ok(());
    }

    if options.store_stats {
        let stats = serde_json::json!({
            "database_path": report.database_path,
            "database_size_bytes": report.database_size_bytes,
            "log_path": report.log_path,
            "log_size_bytes": report.log_size_bytes,
            "log_total_bytes": report.log_total_bytes,
            "history_retention_days": report.history_retention_days,
            "accounts": report.sync_statuses.len(),
        });
        print_contextual_json(stats, fmt, remote_target, &selected_target)?;
        return Ok(());
    }

    print_report_with_context(
        &report,
        fmt,
        options.verbose,
        remote_target,
        &selected_target,
    )?;

    if !remote_target {
        let data_dir = mxr_config::data_dir();
        let db_path = data_dir.join("mxr.db");
        let index_path = data_dir.join("search_index");

        if options.reindex {
            println!("\nReindex requested - this requires daemon restart to take effect.");
            if index_path.exists() {
                std::fs::remove_dir_all(&index_path)?;
                println!("Removed search index directory. Restart daemon to rebuild.");
            }
        }

        if !db_path.exists() {
            println!("\nNext: configure an account, then run `mxr daemon --foreground`.");
        }
    }

    Ok(())
}

async fn collect_selected_report(
    remote_target: bool,
    host: &dyn crate::DaemonHost,
) -> anyhow::Result<DoctorReport> {
    if !remote_target {
        return collect_report(host).await;
    }
    let mut client = IpcClient::connect().await?;
    match client.request(Request::GetDoctorReport).await? {
        Response::Ok {
            data: ResponseData::DoctorReport { report },
        } => Ok(report),
        Response::Error { message, kind, .. } => Err(daemon_response_error(message, kind)),
        other => anyhow::bail!("unexpected doctor response: {other:?}"),
    }
}

fn print_contextual_json(
    value: serde_json::Value,
    format: OutputFormat,
    remote_target: bool,
    target: &serde_json::Value,
) -> anyhow::Result<()> {
    let value = if remote_target {
        serde_json::json!({
            "daemon_target": target,
            "client_local": client_local_metadata()?,
            "daemon": value,
        })
    } else {
        value
    };
    match format {
        OutputFormat::Json => println!("{}", serde_json::to_string_pretty(&value)?),
        OutputFormat::Jsonl => println!("{}", serde_json::to_string(&value)?),
        _ => println!("{}", serde_json::to_string_pretty(&value)?),
    }
    Ok(())
}

fn print_report_with_context(
    report: &DoctorReport,
    format: OutputFormat,
    verbose: bool,
    remote_target: bool,
    target: &serde_json::Value,
) -> anyhow::Result<()> {
    if !remote_target {
        return print_report(report, format, verbose);
    }
    match format {
        OutputFormat::Json | OutputFormat::Jsonl => {
            let value = serde_json::json!({
                "daemon_target": target,
                "client_local": client_local_metadata()?,
                "daemon": report,
            });
            if matches!(format, OutputFormat::Json) {
                println!("{}", serde_json::to_string_pretty(&value)?);
            } else {
                println!("{}", serde_json::to_string(&value)?);
            }
            Ok(())
        }
        _ => {
            println!(
                "Selected daemon: {}",
                target["display"].as_str().unwrap_or("unknown")
            );
            let local = client_local_metadata()?;
            println!(
                "Client runtime: {}",
                local["runtime_instance"].as_str().unwrap_or("unknown")
            );
            println!(
                "Client config: {}",
                local["config_path"].as_str().unwrap_or("unknown")
            );
            println!(
                "Client data: {}",
                local["data_dir"].as_str().unwrap_or("unknown")
            );
            println!(
                "Remediation and next commands below must be run on the selected daemon host."
            );
            print_report(report, format, verbose)
        }
    }
}

/// What only the running daemon can say about itself: whether its
/// address-registry is stale and how its HTML helper has fared. A daemon that
/// cannot answer is already reported by the other checks, so that reads as not
/// stale and no helper counts.
async fn daemon_live_signals() -> (bool, mxr_protocol::HtmlHelperStats) {
    let Ok(mut client) = IpcClient::connect().await else {
        return (false, mxr_protocol::HtmlHelperStats::default());
    };
    match client.request(Request::GetDoctorReport).await {
        Ok(Response::Ok {
            data: ResponseData::DoctorReport { report },
        }) => (report.address_cache_stale, report.html_helper),
        _ => (false, mxr_protocol::HtmlHelperStats::default()),
    }
}

async fn collect_report(host: &dyn crate::DaemonHost) -> anyhow::Result<DoctorReport> {
    let data_dir = mxr_config::data_dir();
    let db_path = data_dir.join("mxr.db");
    let index_path = data_dir.join("search_index");
    let log_path = data_dir.join("logs").join("mxr.log");
    let socket_path = crate::server::resolve_daemon_socket()?;

    let data_dir_exists = data_dir.exists();
    let database_exists = db_path.exists();
    let index_exists = index_path.exists();
    let socket_exists = socket_path.exists();
    let socket_reachable = mxr_transport::UnixConnector::new(socket_path.clone())
        .connect()
        .await
        .is_ok();
    let stale_socket = socket_exists && !socket_reachable;

    let mut daemon_pid = None;
    let mut daemon_running = socket_reachable;
    let mut sync_statuses = Vec::new();
    let mut daemon_protocol_version = 0;
    let mut daemon_version = None;
    let mut daemon_build_id = None;
    let mut repair_required = false;
    let mut restart_required = false;
    let mut semantic_enabled = false;
    let mut semantic_active_profile = None;
    let mut semantic_index_freshness = mxr_protocol::IndexFreshness::Disabled;
    let mut semantic_last_indexed_at = None;
    let mut feature_health = None;

    if socket_reachable {
        if let Ok(mut client) = IpcClient::connect().await {
            match client.request(Request::GetStatus).await {
                Ok(Response::Ok {
                    data:
                        ResponseData::Status {
                            daemon_pid: pid,
                            sync_statuses: statuses,
                            protocol_version,
                            daemon_version: version,
                            daemon_build_id: build_id,
                            repair_required: repair,
                            feature_health: status_feature_health,
                            ..
                        },
                }) => {
                    daemon_pid = pid;
                    sync_statuses = statuses;
                    daemon_protocol_version = protocol_version;
                    daemon_version = version;
                    daemon_build_id = build_id;
                    repair_required = repair;
                    feature_health = status_feature_health;
                    restart_required = crate::server::daemon_requires_restart(
                        daemon_protocol_version,
                        daemon_version.as_deref(),
                        daemon_build_id.as_deref(),
                    );
                }
                _ => {
                    restart_required = true;
                }
            }
            if !restart_required {
                if let Ok(Response::Ok {
                    data: ResponseData::SemanticStatus { snapshot },
                }) = client.request(Request::GetSemanticStatus).await
                {
                    (
                        semantic_enabled,
                        semantic_active_profile,
                        semantic_index_freshness,
                        semantic_last_indexed_at,
                    ) = semantic_freshness_from_snapshot(
                        Some(&snapshot),
                        snapshot.enabled,
                        snapshot.active_profile.as_str(),
                    );
                }
            }
        } else {
            restart_required = true;
        }
    }

    let mut recent_sync_events = Vec::new();
    let mut sync_history = Vec::new();
    let mut data_stats = DoctorDataStats::default();
    if database_exists {
        let store = Store::new(&db_path).await?;
        if sync_statuses.is_empty() {
            sync_statuses = collect_sync_statuses_from_store(&store).await?;
        }
        sync_history = host.sync_history(&store).await.unwrap_or_else(|error| {
            tracing::warn!(%error, "doctor could not summarise sync history");
            Vec::new()
        });
        data_stats = host.doctor_data_stats(store.collect_record_counts().await?);
        if semantic_active_profile.is_none() {
            let config = mxr_config::load_config().unwrap_or_default();
            let active_profile = config.search.semantic.active_profile;
            let active_record = store.get_semantic_profile(active_profile).await?;
            (
                semantic_enabled,
                semantic_active_profile,
                semantic_index_freshness,
                semantic_last_indexed_at,
            ) = semantic_freshness_from_store(
                config.search.semantic.enabled,
                active_profile,
                active_record.as_ref(),
            );
        }
        recent_sync_events = store
            .list_events(10, None, Some("sync"))
            .await?
            .into_iter()
            .map(protocol_event_entry)
            .collect();
    } else {
        daemon_running = false;
    }

    let (address_cache_stale, html_helper) = if socket_reachable {
        daemon_live_signals().await
    } else {
        (false, mxr_protocol::HtmlHelperStats::default())
    };
    let (index_lock_held, index_lock_error) = probe_index_lock(&index_path, socket_reachable);
    let recent_error_logs = host.recent_log_lines(10, Some("error")).unwrap_or_default();
    let lexical_index_freshness =
        lexical_index_freshness(index_exists, repair_required, restart_required);
    let last_successful_sync_at = host.latest_successful_sync_at(&sync_statuses);
    let lexical_last_rebuilt_at = if database_exists {
        let store = Store::new(&db_path).await?;
        store
            .latest_event_timestamp("search", Some("Lexical index rebuilt"))
            .await?
            .map(|value| value.to_rfc3339())
    } else {
        None
    };
    let health_class = if restart_required {
        DaemonHealthClass::RestartRequired
    } else if repair_required
        || stale_socket
        || !data_dir_exists
        || !database_exists
        || !index_exists
        || index_lock_held
    {
        DaemonHealthClass::RepairRequired
    } else if !socket_reachable || sync_statuses.iter().any(|status| !status.healthy) {
        DaemonHealthClass::Degraded
    } else {
        DaemonHealthClass::Healthy
    };
    let recommended_next_steps = recommended_next_steps(
        socket_reachable,
        stale_socket,
        &sync_statuses,
        restart_required,
        repair_required,
    );
    let findings = host.doctor_findings(DoctorFindingInputs {
        sync_statuses: &sync_statuses,
        recent_errors: &recent_error_logs,
        data_dir_exists,
        database_exists,
        index_exists,
        socket_exists: socket_exists && socket_reachable,
        repair_required,
        restart_required,
        semantic_enabled,
        search_worker_stopped: feature_health.as_ref().is_some_and(|health| {
            matches!(health.search, mxr_protocol::FeatureHealth::Degraded { .. })
        }),
        address_cache_stale,
        data_stats: &data_stats,
    });
    let healthy = data_dir_exists
        && database_exists
        && index_exists
        && socket_reachable
        && !index_lock_held
        && matches!(health_class, DaemonHealthClass::Healthy)
        && host.no_error_findings(&findings);

    Ok(DoctorReport {
        healthy,
        health_class,
        lexical_index_freshness,
        last_successful_sync_at,
        lexical_last_rebuilt_at,
        semantic_enabled,
        semantic_active_profile,
        semantic_index_freshness,
        semantic_last_indexed_at,
        feature_health,
        data_stats,
        data_dir_exists,
        database_exists,
        index_exists,
        socket_exists,
        socket_reachable,
        stale_socket,
        daemon_running,
        daemon_pid,
        daemon_protocol_version,
        daemon_version,
        daemon_build_id,
        index_lock_held,
        index_lock_error,
        restart_required,
        repair_required,
        database_path: db_path.display().to_string(),
        database_size_bytes: host.file_size(&db_path),
        index_path: index_path.display().to_string(),
        index_size_bytes: host.dir_size(&index_path),
        log_path: log_path.display().to_string(),
        log_size_bytes: host.file_size(&log_path),
        sync_statuses,
        recent_sync_events,
        recent_error_logs,
        recommended_next_steps,
        findings,
        sync_history,
        log_total_bytes: mxr_config::logging::total_bytes(&data_dir.join("logs")),
        history_retention_days: host
            .history_retention_days_on_disk(&mxr_config::config_file_path()),
        address_cache_stale,
        html_helper,
    })
}

async fn collect_sync_statuses_from_store(store: &Store) -> anyhow::Result<Vec<AccountSyncStatus>> {
    let accounts = store.list_accounts().await?;
    let mut statuses = Vec::new();

    for account in accounts {
        let runtime = store.get_sync_runtime_status(&account.id).await?;
        let cursor = store.get_sync_cursor(&account.id).await?;
        let last_success_at = runtime
            .as_ref()
            .and_then(|row| row.last_success_at)
            .map(|dt| dt.to_rfc3339());
        let last_error = runtime.as_ref().and_then(|row| row.last_error.clone());
        let backoff_until = runtime
            .as_ref()
            .and_then(|row| row.backoff_until)
            .map(|dt| dt.to_rfc3339());
        let sync_in_progress = runtime.as_ref().is_some_and(|row| row.sync_in_progress);

        statuses.push(AccountSyncStatus {
            account_id: account.id,
            account_name: account.name,
            last_attempt_at: runtime
                .as_ref()
                .and_then(|row| row.last_attempt_at)
                .map(|dt| dt.to_rfc3339()),
            last_success_at: last_success_at.clone(),
            last_error,
            failure_class: runtime.as_ref().and_then(|row| row.failure_class.clone()),
            consecutive_failures: runtime.as_ref().map_or(0, |row| row.consecutive_failures),
            backoff_until: backoff_until.clone(),
            sync_in_progress,
            current_cursor_summary: Some(
                runtime
                    .as_ref()
                    .and_then(|row| row.current_cursor_summary.clone())
                    .unwrap_or_else(|| describe_cursor(cursor.as_ref())),
            ),
            last_synced_count: runtime.as_ref().map_or(0, |row| row.last_synced_count),
            healthy: backoff_until.is_none()
                && last_success_at.is_some()
                && runtime
                    .as_ref()
                    .and_then(|row| row.last_error.as_ref())
                    .is_none(),
            progress: None,
        });
    }

    Ok(statuses)
}

fn print_report(report: &DoctorReport, format: OutputFormat, verbose: bool) -> anyhow::Result<()> {
    match format {
        OutputFormat::Json => {
            println!("{}", serde_json::to_string_pretty(report)?);
        }
        OutputFormat::Jsonl => {
            println!("{}", serde_json::to_string(report)?);
        }
        _ => {
            println!("Health:       {}", report.health_class.as_str());
            println!("Healthy:      {}", report.healthy);
            println!(
                "Daemon:       {}{}",
                if report.daemon_running {
                    "running"
                } else {
                    "down"
                },
                daemon_pid_suffix(report.daemon_pid)
            );
            println!(
                "Socket:       {} (exists: {}, stale: {})",
                if report.socket_reachable {
                    "reachable"
                } else {
                    "unreachable"
                },
                report.socket_exists,
                report.stale_socket
            );
            println!(
                "Search index: {} (exists: {}, lock_held: {})",
                report.index_path, report.index_exists, report.index_lock_held
            );
            println!(
                "Database:     {} (exists: {})",
                report.database_path, report.database_exists
            );
            println!(
                "Logs:         {} ({} bytes active, {} bytes with archives)",
                report.log_path, report.log_size_bytes, report.log_total_bytes
            );
            println!(
                "History:      {}",
                history_retention_label(report.history_retention_days)
            );
            println!(
                "Daemon info:  version={} protocol={} build={}",
                report.daemon_version.as_deref().unwrap_or("unknown"),
                report.daemon_protocol_version,
                report.daemon_build_id.as_deref().unwrap_or("unknown")
            );
            println!(
                "Lifecycle:    restart_required={} repair_required={}",
                report.restart_required, report.repair_required
            );
            println!("HTML helper:  {}", report.html_helper.summary());
            println!(
                "Freshness:    last_sync={} lexical={} rebuilt_at={} semantic={} profile={} indexed_at={}",
                report.last_successful_sync_at.as_deref().unwrap_or("never"),
                report.lexical_index_freshness.as_str(),
                report.lexical_last_rebuilt_at.as_deref().unwrap_or("-"),
                report.semantic_index_freshness.as_str(),
                report.semantic_active_profile.as_deref().unwrap_or("-"),
                report.semantic_last_indexed_at.as_deref().unwrap_or("-"),
            );
            println!(
                "Data:         accounts={} labels={} messages={} unread={} starred={} attachments={}",
                report.data_stats.accounts,
                report.data_stats.labels,
                report.data_stats.messages,
                report.data_stats.unread_messages,
                report.data_stats.starred_messages,
                report.data_stats.attachments,
            );
            println!(
                "Records:      bodies={} message_labels={} drafts={} snoozed={} saved={} rules={}",
                report.data_stats.bodies,
                report.data_stats.message_labels,
                report.data_stats.drafts,
                report.data_stats.snoozed,
                report.data_stats.saved_searches,
                report.data_stats.rules,
            );
            println!(
                "Telemetry:    event_log={} sync_log={} runtime_status={} rule_logs={}",
                report.data_stats.event_log,
                report.data_stats.sync_log,
                report.data_stats.sync_runtime_statuses,
                report.data_stats.rule_logs,
            );
            if report.data_stats.semantic_profiles > 0
                || report.data_stats.semantic_chunks > 0
                || report.data_stats.semantic_embeddings > 0
            {
                println!(
                    "Semantic:     profiles={} chunks={} embeddings={} missing_chunks={} missing_embeddings={}",
                    report.data_stats.semantic_profiles,
                    report.data_stats.semantic_chunks,
                    report.data_stats.semantic_embeddings,
                    report.data_stats.messages_missing_semantic_chunks,
                    report.data_stats.semantic_chunks_missing_embeddings,
                );
            }
            if report.data_stats.relationship_drifts > 0 {
                println!(
                    "Relationship: drift_contacts={}",
                    report.data_stats.relationship_drifts
                );
            }

            if let Some(feature_health) = &report.feature_health {
                print_feature_health(feature_health);
            }

            if let Some(error) = &report.index_lock_error {
                println!("Index lock:   {error}");
            }

            println!("\nSync health:");
            if report.sync_statuses.is_empty() {
                println!("  no accounts");
            } else {
                for sync in &report.sync_statuses {
                    println!(
                        "  {}: healthy={} in_progress={} last_success={} last_error={}",
                        sync.account_name,
                        sync.healthy,
                        sync.sync_in_progress,
                        sync.last_success_at.as_deref().unwrap_or("never"),
                        sync.last_error.as_deref().unwrap_or("-"),
                    );
                    if verbose {
                        println!(
                            "    failures={} backoff_until={} cursor={} last_synced_count={}",
                            sync.consecutive_failures,
                            sync.backoff_until.as_deref().unwrap_or("-"),
                            sync.current_cursor_summary.as_deref().unwrap_or("-"),
                            sync.last_synced_count,
                        );
                    }
                }
            }

            if !report.sync_history.is_empty() {
                println!(
                    "\nSync history (newest {} syncs per account):",
                    mxr_protocol::SYNC_HISTORY_WINDOW
                );
                for history in &report.sync_history {
                    println!(
                        "  {}: {} syncs, {} failed, {} unfinished",
                        history.account_name,
                        history.recent_syncs,
                        history.failed_syncs,
                        history.unfinished_syncs,
                    );
                    if let (Some(median), Some(slowest), Some(latest)) = (
                        history.median_duration_secs,
                        history.slowest_duration_secs,
                        history.latest_duration_secs,
                    ) {
                        let trend = match history.trend {
                            Some(SyncDurationTrend::Slower) => ", trend slower",
                            Some(SyncDurationTrend::Faster) => ", trend faster",
                            Some(SyncDurationTrend::Steady) => ", trend steady",
                            None => "",
                        };
                        println!(
                            "    duration: median {}, slowest {}, latest {}{trend}",
                            format_duration(std::time::Duration::from_secs(median)),
                            format_duration(std::time::Duration::from_secs(slowest)),
                            format_duration(std::time::Duration::from_secs(latest)),
                        );
                    } else {
                        println!("    duration: no finished syncs");
                    }
                    if history.recurring_errors.is_empty() {
                        println!("    recurring errors: none");
                    } else {
                        println!("    recurring errors:");
                        for error in &history.recurring_errors {
                            println!(
                                "      {}x {} (last {})",
                                error.count, error.message, error.last_seen_at
                            );
                        }
                    }
                }
            }

            if verbose {
                println!("\nRecent sync events:");
                if report.recent_sync_events.is_empty() {
                    println!("  none");
                } else {
                    for event in &report.recent_sync_events {
                        println!("  {} [{}] {}", event.timestamp, event.level, event.summary);
                    }
                }

                println!("\nRecent error logs:");
                if report.recent_error_logs.is_empty() {
                    println!("  none");
                } else {
                    for line in &report.recent_error_logs {
                        println!("  {line}");
                    }
                }
            }

            if !report.findings.is_empty() {
                println!("\nFindings:");
                for finding in &report.findings {
                    let icon = match finding.severity {
                        mxr_protocol::DoctorFindingSeverity::Error => "✗",
                        mxr_protocol::DoctorFindingSeverity::Warning => "!",
                        mxr_protocol::DoctorFindingSeverity::Info => "·",
                    };
                    println!("  {icon} [{:?}] {}", finding.category, finding.message);
                    for step in &finding.remediation {
                        println!("      → {step}");
                    }
                }
            }

            println!("\nNext:");
            for step in &report.recommended_next_steps {
                println!("  {step}");
            }
        }
    }

    Ok(())
}

fn print_feature_health(report: &FeatureHealthReport) {
    println!("\nFeature health:");
    print_feature_health_row("search", &report.search);
    print_feature_health_row("semantic", &report.semantic);
    print_feature_health_row("summarize", &report.summarize);
    print_feature_health_row("relationship_profile", &report.relationship_profile);
    print_feature_health_row("commitments", &report.commitments);
    print_feature_health_row("draft_assist", &report.draft_assist);
    print_feature_health_row("voice_match", &report.voice_match);
    print_feature_health_row("humanizer", &report.humanizer);
}

fn print_feature_health_row(name: &str, health: &FeatureHealth) {
    match health {
        FeatureHealth::Healthy => println!("  {name:<22} healthy"),
        FeatureHealth::Disabled => println!("  {name:<22} disabled"),
        FeatureHealth::Degraded { reason } => println!("  {name:<22} degraded: {reason}"),
    }
}

fn daemon_pid_suffix(pid: Option<u32>) -> String {
    pid.map(|pid| format!(" (pid {pid})")).unwrap_or_default()
}

fn probe_index_lock(index_path: &std::path::Path, daemon_running: bool) -> (bool, Option<String>) {
    if daemon_running {
        return (false, None);
    }
    if let Some(data_dir) = index_path.parent() {
        if mxr_store::workspace_lease::is_daemon_locked(data_dir) {
            return (
                true,
                Some("LockBusy: another mxr daemon holds the runtime lock".to_string()),
            );
        }
    }
    if !index_path.exists() {
        return (false, None);
    }
    let writer_lock = index_path.join(".tantivy-writer.lock");
    if writer_lock.exists() {
        match std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&writer_lock)
        {
            Ok(file) => match file.try_lock() {
                Ok(()) => {}
                Err(std::fs::TryLockError::WouldBlock) => {
                    return (
                        true,
                        Some(
                            "LockBusy: search index writer lock is held by another process"
                                .to_string(),
                        ),
                    );
                }
                Err(std::fs::TryLockError::Error(error)) => {
                    return (false, Some(error.to_string()));
                }
            },
            Err(error) => {
                return (false, Some(error.to_string()));
            }
        }
    }
    (false, None)
}

fn recommended_next_steps(
    socket_reachable: bool,
    stale_socket: bool,
    sync_statuses: &[AccountSyncStatus],
    restart_required: bool,
    repair_required: bool,
) -> Vec<String> {
    if stale_socket {
        let sock =
            crate::server::resolve_daemon_socket().unwrap_or_else(|_| mxr_config::socket_path());
        return vec![
            format!("rm {}", shell_escape_path(&sock)),
            "mxr daemon --foreground".to_string(),
            "mxr status".to_string(),
        ];
    }

    if !socket_reachable {
        return vec![
            "mxr daemon --foreground".to_string(),
            "mxr logs --level error".to_string(),
            "mxr doctor --verbose".to_string(),
        ];
    }

    if restart_required {
        return vec!["mxr restart".to_string(), "mxr status".to_string()];
    }

    if repair_required {
        return vec![
            "mxr doctor --reindex".to_string(),
            "mxr restart".to_string(),
            "mxr status".to_string(),
        ];
    }

    if sync_statuses.iter().any(|status| !status.healthy) {
        return vec![
            "mxr sync --status".to_string(),
            "mxr logs --level error".to_string(),
            "mxr status".to_string(),
        ];
    }

    vec!["mxr status".to_string()]
}

fn shell_escape_path(path: &std::path::Path) -> String {
    path.display().to_string().replace(' ', "\\ ")
}

/// Fallback cursor summary for the doctor report. The store doesn't
/// hold a live provider, so we can't decode adapter-specific shape
/// here; the loops module caches richer descriptions on
/// `SyncRuntimeStatus.current_cursor_summary` via `provider.describe_cursor`
/// for the normal display path.
fn describe_cursor(cursor: Option<&mxr_core::types::SyncCursor>) -> String {
    match cursor {
        None => "initial".to_string(),
        Some(c) if c.is_empty() => "initial".to_string(),
        Some(c) => format!("opaque len={}", c.as_bytes().len()),
    }
}

fn protocol_event_entry(entry: mxr_store::EventLogEntry) -> EventLogEntry {
    EventLogEntry {
        timestamp: entry.timestamp,
        level: entry.level,
        category: entry.category,
        account_id: entry.account_id,
        message_id: entry.message_id,
        rule_id: entry.rule_id,
        summary: entry.summary,
        details: entry.details,
    }
}

fn lexical_index_freshness(
    index_exists: bool,
    repair_required: bool,
    restart_required: bool,
) -> mxr_protocol::IndexFreshness {
    if repair_required || !index_exists {
        mxr_protocol::IndexFreshness::RepairRequired
    } else if restart_required {
        mxr_protocol::IndexFreshness::Stale
    } else {
        mxr_protocol::IndexFreshness::Current
    }
}

fn semantic_freshness_from_snapshot(
    snapshot: Option<&mxr_core::types::SemanticStatusSnapshot>,
    enabled_fallback: bool,
    active_profile_fallback: &str,
) -> (
    bool,
    Option<String>,
    mxr_protocol::IndexFreshness,
    Option<String>,
) {
    let Some(snapshot) = snapshot else {
        return if enabled_fallback {
            (
                true,
                Some(active_profile_fallback.to_string()),
                mxr_protocol::IndexFreshness::Unknown,
                None,
            )
        } else {
            (false, None, mxr_protocol::IndexFreshness::Disabled, None)
        };
    };

    if !snapshot.enabled {
        return (false, None, mxr_protocol::IndexFreshness::Disabled, None);
    }

    let active_profile = snapshot.active_profile.as_str().to_string();
    let active_record = snapshot
        .profiles
        .iter()
        .find(|profile| profile.profile == snapshot.active_profile);
    let freshness = match active_record.map(|profile| profile.status) {
        Some(mxr_core::types::SemanticProfileStatus::Ready) => {
            mxr_protocol::IndexFreshness::Current
        }
        Some(
            mxr_core::types::SemanticProfileStatus::Indexing
            | mxr_core::types::SemanticProfileStatus::Pending,
        ) => mxr_protocol::IndexFreshness::Indexing,
        Some(mxr_core::types::SemanticProfileStatus::Error) => mxr_protocol::IndexFreshness::Error,
        None => mxr_protocol::IndexFreshness::Stale,
    };

    (
        true,
        Some(active_profile),
        freshness,
        active_record
            .and_then(|profile| profile.last_indexed_at)
            .map(|value| value.to_rfc3339()),
    )
}

fn semantic_freshness_from_store(
    enabled: bool,
    active_profile: mxr_core::SemanticProfile,
    active_record: Option<&mxr_core::types::SemanticProfileRecord>,
) -> (
    bool,
    Option<String>,
    mxr_protocol::IndexFreshness,
    Option<String>,
) {
    if !enabled {
        return (false, None, mxr_protocol::IndexFreshness::Disabled, None);
    }

    let freshness = match active_record.map(|profile| profile.status) {
        Some(mxr_core::types::SemanticProfileStatus::Ready) => {
            mxr_protocol::IndexFreshness::Current
        }
        Some(
            mxr_core::types::SemanticProfileStatus::Indexing
            | mxr_core::types::SemanticProfileStatus::Pending,
        ) => mxr_protocol::IndexFreshness::Indexing,
        Some(mxr_core::types::SemanticProfileStatus::Error) => mxr_protocol::IndexFreshness::Error,
        None => mxr_protocol::IndexFreshness::Stale,
    };

    (
        true,
        Some(active_profile.as_str().to_string()),
        freshness,
        active_record
            .and_then(|profile| profile.last_indexed_at)
            .map(|value| value.to_rfc3339()),
    )
}

/// One row of the rebuild-analytics summary. Distinguishes
/// "0 = nothing was wrong" (✓ + interpretive label) from "N = fixed
/// N items" (← fixed) so the user can tell at a glance which steps
/// did real work and which were already healthy.
fn print_rebuild_row(label: &str, count: u32, healthy_hint: &str) {
    if count == 0 {
        println!(
            "  {label}: {:>7}  ✓ {healthy_hint}",
            format_thousands(count)
        );
    } else {
        println!("  {label}: {:>7}  ← fixed", format_thousands(count));
    }
}

fn format_duration(d: std::time::Duration) -> String {
    let ms = d.as_millis();
    if ms < 1000 {
        format!("{ms}ms")
    } else if ms < 60_000 {
        format!("{:.1}s", d.as_secs_f64())
    } else {
        let mins = d.as_secs() / 60;
        let secs = d.as_secs() % 60;
        format!("{mins}m {secs}s")
    }
}

fn history_retention_label(days: Option<u32>) -> String {
    match days {
        Some(0) => "kept forever (automatic prune off)".to_string(),
        Some(days) => format!(
            "kept {days} days, pruned daily (sync keeps the newest {} rows per account)",
            mxr_protocol::SYNC_HISTORY_WINDOW
        ),
        None => "unknown (config unreadable or daemon predates this field)".to_string(),
    }
}

fn compaction_text(report: &mxr_protocol::StoreCompactionReport) -> String {
    use super::storage::human_bytes;
    let mut text = String::new();
    if report.compacted {
        let after = report.database_bytes_after.unwrap_or(report.database_bytes);
        text.push_str(&format!(
            "Compacted the database from {} to {}",
            human_bytes(report.database_bytes),
            human_bytes(after)
        ));
        if let Some(ms) = report.elapsed_ms {
            text.push_str(&format!(
                " in {}",
                format_duration(std::time::Duration::from_millis(ms))
            ));
        }
        text.push_str(".\n");
        return text;
    }
    text.push_str(&format!(
        "Database: {}, of which {} is free and can be reclaimed.\n",
        human_bytes(report.database_bytes),
        human_bytes(report.reclaimable_bytes)
    ));
    text.push_str(&format!(
        "Compaction needs {} free on the data disk; {} is free.\n",
        human_bytes(report.required_disk_bytes),
        human_bytes(report.available_disk_bytes)
    ));
    if report.incremental_vacuum {
        text.push_str("Freed space already returns to the disk every hour.\n");
    } else {
        text.push_str(
            "After compaction, freed space returns to the disk every hour without another rewrite.\n",
        );
    }
    if report.available_disk_bytes < report.required_disk_bytes {
        text.push_str("Not enough disk space to compact now.\n");
    } else {
        text.push_str("Run `mxr doctor --compact` to compact. Writes wait while it runs.\n");
    }
    text
}

#[cfg(test)]
mod compaction_text_tests {
    use super::compaction_text;
    use mxr_protocol::StoreCompactionReport;

    fn report() -> StoreCompactionReport {
        StoreCompactionReport {
            database_bytes: 12 * 1024 * 1024 * 1024,
            reclaimable_bytes: 5 * 1024 * 1024 * 1024,
            required_disk_bytes: 14 * 1024 * 1024 * 1024,
            available_disk_bytes: 40 * 1024 * 1024 * 1024,
            incremental_vacuum: false,
            compacted: false,
            database_bytes_after: None,
            elapsed_ms: None,
        }
    }

    #[test]
    fn preview_names_what_it_reclaims_and_whether_the_disk_has_room() {
        let text = compaction_text(&report());
        assert!(text.contains("12.0 GB, of which 5.0 GB is free"), "{text}");
        assert!(text.contains("Run `mxr doctor --compact`"), "{text}");

        let short = StoreCompactionReport {
            available_disk_bytes: 1024,
            ..report()
        };
        assert!(compaction_text(&short).contains("Not enough disk space"));
    }

    #[test]
    fn a_finished_compaction_reports_the_new_size() {
        let done = StoreCompactionReport {
            compacted: true,
            database_bytes_after: Some(7 * 1024 * 1024 * 1024),
            elapsed_ms: Some(95_000),
            ..report()
        };
        let text = compaction_text(&done);
        assert!(
            text.starts_with("Compacted the database from 12.0 GB to 7.0 GB"),
            "{text}"
        );
    }
}
