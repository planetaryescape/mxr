#![cfg_attr(
    test,
    expect(
        clippy::unwrap_used,
        reason = "unit tests unwrap CLI fixtures and JSON fields for direct failures"
    )
)]

pub mod cli;
pub mod cli_error;
pub mod commands;
pub mod host;
pub mod ipc_client;
pub mod local_read;
pub mod output;
pub mod platform;
pub mod query;
pub mod server;
pub(crate) mod service_manager;
#[cfg(test)]
pub(crate) mod test_fixtures;

use clap::Parser;
use cli::{unsupported_command_guidance, Cli, Command, DaemonAction, DemoAction, KeysAction};
pub use host::DaemonHost;
use std::future::Future;
use std::pin::Pin;

pub async fn run_cli(args: Vec<String>, host: &dyn DaemonHost) -> anyhow::Result<()> {
    if let Some(guidance) = unsupported_command_guidance(&args) {
        anyhow::bail!(guidance);
    }
    let cli = Cli::parse_from(&args);
    run_parsed_cli(cli, host).await
}

fn ensure_web_target_supported(
    remote_host: Option<&str>,
    _action: Option<&cli::WebAction>,
) -> anyhow::Result<()> {
    if matches!(_action, Some(cli::WebAction::Key | cli::WebAction::Stop)) {
        return Ok(());
    }
    if remote_host.is_some() {
        anyhow::bail!("Legacy --remote-host token URLs are unsupported. Pair with `mxr connect https://host --confirm`, then run `mxr web`.");
    }
    let target = server::selected_daemon_target()?;
    if target.is_remote() && !target.is_paired_remote() {
        anyhow::bail!("Remote web requires a saved paired HTTPS connection; use mxr connect instead of legacy transport overrides");
    }
    Ok(())
}

/// One command's future, built by [`boxed`].
type CommandFuture<'a> = Pin<Box<dyn Future<Output = anyhow::Result<()>> + 'a>>;

/// Builds `make`'s future in a frame of its own and boxes it. A debug build
/// gives every local of an async fn its own stack slot, so the command futures
/// `run_parsed_cli` used to build inline, one per arm of its match, made a
/// 6.4 MB poll frame (2026-11-04, arm64); built here, they never share one.
fn boxed<'a, F, Fut>(make: F) -> CommandFuture<'a>
where
    F: FnOnce() -> Fut,
    Fut: Future<Output = anyhow::Result<()>> + 'a,
{
    Box::pin(make())
}

async fn run_parsed_cli(mut cli: Cli, host: &dyn DaemonHost) -> anyhow::Result<()> {
    if cli.local_read {
        local_read::enter(&mut cli.command)?;
    }
    match cli.command.take() {
        Some(Command::Backup { action }) => return commands::backup::run(action, host).await,
        Some(Command::Updates {
            action: Some(cli::UpdatesAction::AlertAudit),
            format,
            cut,
            expired,
            account,
        }) => {
            anyhow::ensure!(cut.is_none() && !expired && account.is_none(),
                "alert-audit assesses all local stored alerts; --cut, --expired and --account are not supported");
            return commands::alert_audit::run(format).await;
        }
        command => cli.command = command,
    }
    let is_demo_command = matches!(cli.command, Some(Command::Demo { .. }));
    if !is_demo_command {
        commands::demo::apply_active_environment()?;
    }

    if let Some(Command::Demo {
        action,
        reset,
        messages,
        ..
    }) = &cli.command
    {
        if action.is_some() {
            commands::demo::apply_active_environment()?;
        } else {
            commands::demo::prepare_environment(*messages)?;
            if *reset {
                commands::demo::reset_profile().await?;
            }
        }
    }

    let owns_terminal = tracing_stderr_allowed(&cli.command);
    if !matches!(cli.command, Some(Command::Logs { .. })) {
        init_tracing(owns_terminal)?;
    }

    if !matches!(
        cli.command,
        Some(
            Command::Connect { .. }
                | Command::Serve { .. }
                | Command::Setup { .. }
                | Command::Daemon { .. }
                | Command::Restart
                | Command::Mcp { .. }
                | Command::Demo { .. }
                | Command::Config { .. }
                | Command::Version
                | Command::Completions { .. }
        )
    ) {
        crate::server::note_open_connection_request();
    }

    let command = match cli.command {
        Some(Command::Connect {
            allow_send,
            allow_triage,
            allow_ai,
            cancel_pairing,
            restart_pairing,
            forget_cleanup,
            url,
            local,
            status,
            name,
            dry_run,
            confirm,
            format,
        }) => boxed(move || async move {
            commands::connect::run(commands::connect::ConnectCommand {
                url,
                local,
                status,
                name,
                dry_run,
                confirm,
                allow_send,
                allow_triage,
                allow_ai,
                cancel_pairing,
                restart_pairing,
                forget_cleanup,
                format,
            })
            .await?;
            anyhow::Ok(())
        }),
        Some(Command::Serve {
            action,
            format,
            foreground,
            public_origin,
            listen,
            dry_run,
        }) => boxed(move || async move {
            if dry_run && action.is_some() {
                anyhow::bail!("`mxr serve --dry-run` previews only the foreground gateway; put `--dry-run` after the serve action to preview pairing or client changes (for example, `mxr serve pair approve <request-id> --dry-run`)");
            }
            if foreground {
                if action.is_some() {
                    anyhow::bail!("--foreground cannot be combined with a serve action");
                }
                if !listen.ip().is_loopback() {
                    anyhow::bail!("Gateway requires a loopback listen address");
                }
                let public_origin = public_origin
                    .as_deref()
                    .map(commands::serve::normalize_public_origin)
                    .transpose()?;
                if dry_run {
                    crate::output::print_json(
                        &serde_json::json!({"listen":listen,"foreground":true,"public_origin":public_origin,"selection_source":"explicit_local_profile","dry_run":true}),
                        format.unwrap_or(cli::OutputFormat::Json),
                    )?;
                } else {
                    commands::serve::prepare_foreground().await?;
                    if let Some(origin) = public_origin {
                        mxr_web::remote_gateway::serve_with_origin(
                            mxr_config::socket_path(),
                            listen,
                            origin.clone(),
                            || {
                                commands::serve::record_foreground(&origin, listen)
                                    .map_err(std::io::Error::other)
                            },
                        )
                        .await?;
                    } else {
                        mxr_web::remote_gateway::serve(mxr_config::socket_path(), listen).await?;
                    }
                }
            } else {
                if public_origin.is_some() {
                    anyhow::bail!("--public-origin requires --foreground; use `serve setup --public-origin` for supervised hosting");
                }
                commands::serve::run(action, format).await?;
            }
            anyhow::Ok(())
        }),
        Some(Command::Daemon {
            action: Some(DaemonAction::DialStdio),
            ..
        }) => boxed(move || async move {
            commands::daemon::run().await?;
            anyhow::Ok(())
        }),
        Some(Command::Daemon {
            action: None,
            stdio: true,
            ..
        }) => boxed(move || async move {
            host.run_stdio().await?;
            anyhow::Ok(())
        }),
        Some(Command::Daemon {
            action: Some(DaemonAction::Stop { dry_run, confirm }),
            ..
        }) => boxed(move || async move {
            commands::serve::stop_daemon(confirm && !dry_run).await?;
            anyhow::Ok(())
        }),
        Some(Command::Daemon {
            action: None,
            no_bridge,
            bridge_port,
            ..
        }) => boxed(move || async move {
            if std::env::var_os("MXR_DAEMON_CLIENT_AUTOSTART").is_some() {
                anyhow::ensure!(
                    !commands::serve::daemon_desired_stopped()?,
                    "This hosted daemon was explicitly stopped; a client cannot restart it"
                );
            } else {
                commands::serve::mark_daemon_started()?;
                server::take_over_from_client_daemon().await?;
            }
            host.run_daemon(no_bridge, bridge_port).await?;
            anyhow::Ok(())
        }),
        Some(Command::Restart) => boxed(move || async move {
            crate::server::restart_daemon().await?;
            anyhow::Ok(())
        }),
        Some(Command::Mcp { action }) => boxed(move || async move {
            match action {
                cli::McpCommand::Serve => mxr_mcp::serve_stdio().await?,
            }
            anyhow::Ok(())
        }),

        Some(Command::Recovery { action }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::recovery::run(action).await?;
            anyhow::Ok(())
        }),
        Some(Command::Backup { action }) => boxed(move || async move {
            commands::backup::run(action, host).await?;
            anyhow::Ok(())
        }),
        Some(Command::Version) => boxed(move || async move {
            commands::version::run();
            anyhow::Ok(())
        }),
        Some(Command::Config { action }) => boxed(move || async move {
            commands::config::run(action, host).await?;
            anyhow::Ok(())
        }),
        Some(Command::Completions { shell }) => boxed(move || async move {
            tokio::task::spawn_blocking(move || commands::completions::run(shell)).await??;
            anyhow::Ok(())
        }),
        Some(Command::Doctor {
            reindex,
            reindex_semantic,
            backfill_semantic,
            check,
            semantic_status,
            verbose,
            index_stats,
            store_stats,
            rebuild_analytics,
            refresh_contacts,
            recompute_link_counts,
            compact,
            dry_run,
            format,
        }) => boxed(move || async move {
            commands::doctor::run(
                commands::doctor::DoctorRunOptions {
                    reindex,
                    reindex_semantic,
                    backfill_semantic,
                    check,
                    semantic_status,
                    recompute_link_counts,
                    verbose,
                    index_stats,
                    store_stats,
                    rebuild_analytics,
                    refresh_contacts,
                    compact,
                    dry_run,
                    format,
                },
                host,
            )
            .await?;
            anyhow::Ok(())
        }),
        Some(Command::Logs {
            no_follow,
            level,
            since,
            search,
            limit,
            purge,
            dry_run,
            format,
        }) => boxed(move || async move {
            commands::logs::run(
                commands::logs::LogRunOptions {
                    no_follow,
                    level,
                    since,
                    search,
                    limit,
                    purge,
                    dry_run,
                    format,
                },
                host,
            )
            .await?;
            anyhow::Ok(())
        }),
        Some(Command::Reset {
            hard,
            dry_run,
            including_config,
            yes_i_understand_this_destroys_local_state,
        }) => boxed(move || async move {
            commands::reset::run(commands::reset::ResetOptions {
                require_hard: true,
                hard,
                dry_run,
                including_config,
                yes_i_understand_this_destroys_local_state,
            })
            .await?;
            anyhow::Ok(())
        }),
        Some(Command::Burn {
            dry_run,
            including_config,
            yes_i_understand_this_destroys_local_state,
        }) => boxed(move || async move {
            commands::reset::run(commands::reset::ResetOptions {
                require_hard: false,
                hard: true,
                dry_run,
                including_config,
                yes_i_understand_this_destroys_local_state,
            })
            .await?;
            anyhow::Ok(())
        }),
        Some(Command::BugReport {
            edit,
            stdout,
            clipboard,
            github,
            output,
            verbose,
            full_logs,
            no_sanitize,
            since,
        }) => boxed(move || async move {
            commands::bug_report::run(
                commands::bug_report::BugReportOptions {
                    edit,
                    stdout,
                    clipboard,
                    github,
                    output,
                    verbose,
                    full_logs,
                    no_sanitize,
                    since,
                },
                host,
            )
            .await?;
            anyhow::Ok(())
        }),
        Some(Command::Apps { action, format }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::apps::run(action, format).await
        }),
        Some(Command::Accounts { action, format }) => boxed(move || async move {
            if !matches!(action, Some(cli::AccountsAction::Repair { .. })) {
                crate::server::ensure_daemon_running().await?;
            }
            commands::accounts::run(action, format, host).await?;
            anyhow::Ok(())
        }),

        Some(command @ (Command::Search(_) | Command::Count(_))) => boxed(move || async move {
            let client = match query::running_client(std::env::current_exe()?).await {
                Some(client) => client,
                None => {
                    crate::server::ensure_daemon_running().await?;
                    ipc_client::IpcClient::connect().await?
                }
            };
            query::execute(client, command).await
        }),
        Some(Command::Triage {
            query,
            account,
            format,
            limit,
            mode,
            sort,
            verdict,
        }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::triage::run(query, account, format, limit, mode, sort, verdict).await?;
            anyhow::Ok(())
        }),
        Some(Command::Cat {
            message_id,
            search,
            account,
            first,
            limit,
            view,
            assets,
            raw,
            html,
            format,
        }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::cat::run(commands::cat::CatRunOptions {
                message_id,
                search,
                account,
                first,
                limit,
                view,
                assets,
                raw,
                html,
                format,
            })
            .await?;
            anyhow::Ok(())
        }),
        Some(Command::Thread {
            thread_id,
            search,
            account,
            first,
            limit,
            format,
        }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::thread::run(thread_id, search, account, first, limit, format).await?;
            anyhow::Ok(())
        }),
        Some(Command::ThreadPreview { thread_ids, format }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::thread_preview::run(thread_ids, format).await?;
            anyhow::Ok(())
        }),
        Some(Command::Threads {
            account,
            label,
            limit,
            offset,
            sort,
            format,
        }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::threads::run(account, label, limit, offset, sort, format).await?;
            anyhow::Ok(())
        }),
        Some(Command::Export {
            thread_id,
            search,
            account,
            format,
            output,
        }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::export::run(thread_id, search, account, format, output).await?;
            anyhow::Ok(())
        }),
        Some(Command::Headers {
            message_id,
            search,
            account,
            first,
            limit,
            format,
        }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::headers::run(message_id, search, account, first, limit, format).await?;
            anyhow::Ok(())
        }),
        Some(Command::Saved {
            action,
            account,
            format,
        }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::saved::run(action, account, format).await?;
            anyhow::Ok(())
        }),
        Some(Command::Replies {
            action,
            account,
            format,
        }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::replies::run(action, account, format).await?;
            anyhow::Ok(())
        }),
        Some(Command::Snippets { action, format }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::snippets::run(action, format).await?;
            anyhow::Ok(())
        }),
        Some(Command::Todo {
            action,
            account,
            format,
        }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::todo::run(action, account, format).await?;
            anyhow::Ok(())
        }),
        Some(Command::Messages {
            action,
            account,
            format,
        }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::messages::run(action, account, format).await?;
            anyhow::Ok(())
        }),
        Some(Command::Records {
            action,
            account,
            format,
        }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::records::run(action, account, format).await?;
            anyhow::Ok(())
        }),
        Some(Command::Updates {
            action,
            cut,
            expired,
            account,
            format,
        }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::updates::run(action, cut, expired, account, format).await?;
            anyhow::Ok(())
        }),
        Some(Command::Code {
            all,
            copy,
            account,
            format,
        }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::code::run(account, all, copy, format).await?;
            anyhow::Ok(())
        }),
        Some(Command::Now { account, format }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::now::run(account, format).await?;
            anyhow::Ok(())
        }),
        Some(Command::Arrivals {
            action,
            account,
            format,
        }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::arrivals::run_arrivals(action, account, format).await?;
            anyhow::Ok(())
        }),
        Some(Command::Move {
            message_id,
            mode,
            sender,
            dry_run,
            not_sure,
            format,
        }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::arrivals::run_move(message_id, mode, sender, dry_run, not_sure, format)
                .await?;
            anyhow::Ok(())
        }),
        Some(Command::Corrections {
            action,
            account,
            limit,
            format,
        }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::arrivals::run_corrections(action, account, limit, format).await?;
            anyhow::Ok(())
        }),
        Some(Command::Keys {
            action: Some(KeysAction::Check { file }),
            format,
            ..
        }) => boxed(move || async move {
            commands::keys::check(file, format)?;
            anyhow::Ok(())
        }),
        Some(Command::Keys {
            action,
            client,
            context,
            format,
        }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::keys::run(action, client, context, format).await?;
            anyhow::Ok(())
        }),
        Some(Command::Modes { action, format }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::modes::run(action, format).await?;
            anyhow::Ok(())
        }),
        Some(Command::Deliveries {
            action,
            account,
            format,
        }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::deliveries::run(action, account, format).await?;
            anyhow::Ok(())
        }),
        Some(Command::Signatures { action, format }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::signatures::run(action, format).await?;
            anyhow::Ok(())
        }),
        Some(Command::Sender {
            action,
            email,
            account,
            format,
        }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            match (action, email) {
                (Some(action), _) => commands::places::sender_action(action).await?,
                (None, Some(email)) => commands::sender::run(email, account, format).await?,
                (None, None) => anyhow::bail!("give a sender's email address"),
            }
            anyhow::Ok(())
        }),
        Some(Command::Reading {
            action,
            account,
            format,
        }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::reading::run(action, account, format).await?;
            anyhow::Ok(())
        }),
        Some(Command::PaperTrail { args }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::places::list(mxr_protocol::MailPlaceData::PaperTrail, args).await?;
            anyhow::Ok(())
        }),
        Some(Command::Sweep {
            place,
            sender,
            account,
            dry_run,
            yes,
            format,
        }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::places::sweep(place, sender, account, dry_run, yes, format).await?;
            anyhow::Ok(())
        }),
        Some(Command::Pin {
            message_ids,
            format,
        }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::places::pin(message_ids, true, format).await?;
            anyhow::Ok(())
        }),
        Some(Command::Unpin {
            message_ids,
            format,
        }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::places::pin(message_ids, false, format).await?;
            anyhow::Ok(())
        }),
        Some(Command::Why { message_id, format }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::places::why(message_id, format).await?;
            anyhow::Ok(())
        }),
        Some(Command::Profile {
            email,
            account,
            rebuild,
            format,
        }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::profile::run(email, account, rebuild, format).await?;
            anyhow::Ok(())
        }),
        Some(Command::Relationships { action }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::relationships::run(action).await?;
            anyhow::Ok(())
        }),
        Some(Command::Commitments {
            action,
            contact,
            status,
            account,
            format,
        }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::commitments::run(action, contact, status, account, format).await?;
            anyhow::Ok(())
        }),
        Some(Command::Owed {
            account,
            older_than_days,
            within_days,
            limit,
            all,
            format,
        }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::owed::run(account, older_than_days, within_days, limit, all, format).await?;
            anyhow::Ok(())
        }),
        Some(Command::Desk {
            action,
            account,
            limit,
            gists,
            format,
        }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            match action {
                Some(action) => commands::desk::run_action(action).await?,
                None => commands::desk::run(account, limit, gists, format).await?,
            }
            anyhow::Ok(())
        }),
        Some(Command::SuggestRecipients {
            draft,
            subject,
            body_stdin,
            account,
            limit,
            format,
        }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::suggest_recipients::run(draft, subject, body_stdin, account, limit, format)
                .await?;
            anyhow::Ok(())
        }),
        Some(Command::Expert {
            message_id,
            query,
            include_self,
            account,
            limit,
            format,
        }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::expert::run(message_id, query, include_self, account, limit, format).await?;
            anyhow::Ok(())
        }),
        Some(Command::Whois {
            query,
            account,
            limit,
            format,
        }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::whois::run(query, account, limit, format).await?;
            anyhow::Ok(())
        }),
        Some(Command::Briefing { action }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::briefing::run(action).await?;
            anyhow::Ok(())
        }),
        Some(Command::Cadence { action }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::cadence::run(action).await?;
            anyhow::Ok(())
        }),
        Some(Command::SendTime {
            recipients,
            account,
            at,
            format,
        }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::send_time::run(recipients, account, at, format).await?;
            anyhow::Ok(())
        }),
        Some(Command::Time {
            phrase,
            now,
            format,
        }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::time::run(phrase.join(" "), now, format).await?;
            anyhow::Ok(())
        }),
        Some(Command::Decisions {
            action,
            account,
            topic,
            since_days,
            limit,
            format,
        }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::decisions::run(action, account, topic, since_days, limit, format).await?;
            anyhow::Ok(())
        }),
        Some(Command::Ask {
            question,
            account,
            from,
            to,
            after,
            before,
            mode,
            limit,
            format,
        }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::ask::run(commands::ask::ArchiveAskRunOptions {
                question,
                account,
                from,
                to,
                after,
                before,
                mode,
                limit,
                format,
            })
            .await?;
            anyhow::Ok(())
        }),
        Some(Command::Voice {
            action,
            account,
            format,
        }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::voice::run(action, account, format).await?;
            anyhow::Ok(())
        }),
        Some(Command::Humanize { action, format }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::humanize::run(action, format).await?;
            anyhow::Ok(())
        }),
        Some(Command::Screener {
            action,
            account,
            format,
        }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::screener::run(action, account, format).await?;
            anyhow::Ok(())
        }),
        Some(Command::Setup { demo, key, force }) => boxed(move || async move {
            commands::setup::run(demo, key, force, host).await?;
            anyhow::Ok(())
        }),
        Some(Command::Demo {
            action,
            messages,
            no_tui,
            ..
        }) => boxed(move || async move {
            match action {
                None => commands::demo::run(messages, no_tui).await?,
                Some(DemoAction::Stop) => commands::demo::stop().await?,
                Some(DemoAction::Status) => commands::demo::status()?,
                Some(DemoAction::Reset) => {
                    commands::demo::reset_profile().await?;
                    println!("Demo profile wiped. Run `mxr demo` to re-seed.");
                }
            }
            anyhow::Ok(())
        }),
        Some(Command::Summarize {
            thread_id,
            search,
            account,
            first,
            limit,
            format,
        }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::summarize::run(thread_id, search, account, first, limit, format).await?;
            anyhow::Ok(())
        }),
        Some(Command::DraftAssist {
            thread_id,
            instruction,
            search,
            account,
            first,
            limit,
            instruct,
            register,
            length,
            format,
        }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            let instruction_text = instruct.or(instruction).ok_or_else(|| {
                anyhow::anyhow!(
                    "Provide an instruction: a positional argument or `--instruct \"...\"`"
                )
            })?;
            commands::draft_assist::run(commands::draft_assist::DraftAssistRunOptions {
                thread_id,
                search,
                account,
                first,
                limit,
                instruction: instruction_text,
                register,
                length,
                format,
            })
            .await?;
            anyhow::Ok(())
        }),
        Some(Command::Draft {
            action,
            to,
            purpose,
            account,
            register,
            length,
            format,
        }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::draft::run(action, to, purpose, account, register, length, format).await?;
            anyhow::Ok(())
        }),
        Some(Command::Classify {
            action,
            account,
            format,
        }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::classify::run(action, account, format).await?;
            anyhow::Ok(())
        }),
        Some(Command::Remind {
            message_id,
            account,
            when,
            cancel,
        }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::remind::run(message_id, account, when, cancel).await?;
            anyhow::Ok(())
        }),
        Some(Command::Semantic { action, format }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::semantic::run(action, format).await?;
            anyhow::Ok(())
        }),
        Some(Command::Assistant { action, format }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::assistant::run(action, format).await?;
            anyhow::Ok(())
        }),
        Some(Command::Llm { action, format }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::llm::run(action, format, host).await?;
            anyhow::Ok(())
        }),
        Some(Command::Chimes { action, format }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::chimes::run(action, format).await?;
            anyhow::Ok(())
        }),
        Some(Command::Subscriptions {
            limit,
            account,
            rank,
            format,
        }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::subscriptions::run(limit, account, rank, format).await?;
            anyhow::Ok(())
        }),
        Some(Command::Senders {
            top,
            account,
            since,
            format,
        }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::senders::run(top, account, since, format).await?;
            anyhow::Ok(())
        }),
        Some(Command::Storage {
            by,
            limit,
            account,
            format,
        }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::storage::run(by, limit, account, format).await?;
            anyhow::Ok(())
        }),
        Some(Command::Stale {
            mine,
            theirs,
            older_than_days,
            within_days,
            limit,
            account,
            format,
        }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::stale::run(
                mine,
                theirs,
                older_than_days,
                within_days,
                limit,
                account,
                format,
            )
            .await?;
            anyhow::Ok(())
        }),
        Some(Command::Contacts { action, format }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::contacts::run(action, format).await?;
            anyhow::Ok(())
        }),
        Some(Command::ResponseTime {
            theirs,
            counterparty,
            since_days,
            account,
            format,
        }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::response_time::run(theirs, counterparty, since_days, account, format).await?;
            anyhow::Ok(())
        }),
        Some(Command::Wrapped {
            ytd,
            year,
            since_days,
            account,
            format,
        }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::wrapped::run(ytd, year, since_days, account, format).await?;
            anyhow::Ok(())
        }),
        Some(Command::Sync {
            account,
            all,
            dry_run,
            status,
            wait,
            wait_timeout_secs,
            format,
        }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::sync_cmd::run(
                account,
                all,
                dry_run,
                status,
                wait,
                wait_timeout_secs,
                format,
            )
            .await?;
            anyhow::Ok(())
        }),
        Some(Command::Status {
            format,
            watch,
            freshness,
            account,
            limit,
        }) => boxed(move || async move {
            if !commands::diagnostics::selected_target_metadata()?.1 {
                crate::server::ensure_daemon_running().await?;
            }
            if freshness {
                commands::freshness::run(account.as_deref(), limit, format).await?;
            } else {
                commands::status::run(format, watch).await?;
            }
            anyhow::Ok(())
        }),
        Some(Command::Web {
            action,
            host,
            port,
            print_url,
            session_json,
            no_open,
            auto_port,
            strict_port,
            remote_host,
            foreground,
            detached_child,
        }) => boxed(move || async move {
            ensure_web_target_supported(remote_host.as_deref(), action.as_ref())?;
            if !server::selected_daemon_target()?.is_remote()
                && !matches!(action, Some(cli::WebAction::Key | cli::WebAction::Stop))
            {
                crate::server::ensure_daemon_running().await?;
            }
            commands::web::run(commands::web::Args {
                action,
                host,
                port,
                print_url,
                session_json,
                no_open,
                auto_port,
                strict_port,
                foreground,
                detached_child,
            })
            .await?;
            anyhow::Ok(())
        }),
        Some(Command::Events { event_type, format }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::events::run(event_type, format).await?;
            anyhow::Ok(())
        }),
        Some(Command::Activity { action }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::activity::run(action).await?;
            anyhow::Ok(())
        }),
        Some(Command::History {
            category,
            category_prefix,
            level,
            search,
            since,
            until,
            offset,
            limit,
            format,
        }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::history::run(commands::history::HistoryRunOptions {
                category,
                category_prefix,
                level,
                search,
                since,
                until,
                offset,
                limit,
                format,
            })
            .await?;
            anyhow::Ok(())
        }),
        Some(Command::Notify { format, watch }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::notify::run(format, watch).await?;
            anyhow::Ok(())
        }),
        Some(Command::Labels {
            action,
            account,
            format,
        }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::labels::run(action, account, format).await?;
            anyhow::Ok(())
        }),
        Some(Command::Categories {
            action,
            account,
            format,
        }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::categories::run(action, account, format).await?;
            anyhow::Ok(())
        }),
        Some(Command::Rules { action, format }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::rules::run(action, format).await?;
            anyhow::Ok(())
        }),

        Some(Command::Compose {
            to,
            cc,
            bcc,
            subject,
            body,
            body_stdin,
            html_file,
            html_stdin,
            text_file,
            inline,
            signature_html,
            attach,
            from,
            account,
            signature,
            no_signature,
            yes,
            draft,
            dry_run,
            format,
            check,
            no_llm,
            action,
        }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            if let Some(action) = action {
                commands::compose_assist::run(*action, format).await?;
            } else {
                let options = commands::mutations::ComposeOptions {
                    to,
                    cc,
                    bcc,
                    subject,
                    body,
                    body_stdin,
                    html_file,
                    html_stdin,
                    text_file,
                    inline,
                    signature_html,
                    attach,
                    from,
                    account,
                    signature,
                    no_signature,
                    yes,
                    draft,
                    dry_run,
                    format,
                };
                if check {
                    commands::mutations::compose_check(options, no_llm).await?;
                } else {
                    commands::mutations::compose(options).await?;
                }
            }
            anyhow::Ok(())
        }),
        Some(Command::Reply {
            message_id,
            account,
            from,
            body,
            body_stdin,
            attach,
            signature,
            no_signature,
            yes,
            draft,
            dry_run,
            remind_after,
            format,
        }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::mutations::reply(commands::mutations::ReplyCommand {
                message_id,
                account,
                from,
                body,
                body_stdin,
                attach,
                signature,
                no_signature,
                yes,
                draft,
                dry_run,
                remind_after,
                format,
            })
            .await?;
            anyhow::Ok(())
        }),
        Some(Command::ReplyAll {
            message_id,
            account,
            from,
            body,
            body_stdin,
            attach,
            signature,
            no_signature,
            yes,
            draft,
            dry_run,
            remind_after,
            format,
        }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::mutations::reply_all(commands::mutations::ReplyCommand {
                message_id,
                account,
                from,
                body,
                body_stdin,
                attach,
                signature,
                no_signature,
                yes,
                draft,
                dry_run,
                remind_after,
                format,
            })
            .await?;
            anyhow::Ok(())
        }),
        Some(Command::Forward {
            message_id,
            account,
            from,
            to,
            body,
            body_stdin,
            attach,
            signature,
            no_signature,
            yes,
            draft,
            dry_run,
            format,
        }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::mutations::forward(commands::mutations::ForwardCommand {
                message_id,
                account,
                from,
                to,
                body,
                body_stdin,
                attach,
                signature,
                no_signature,
                yes,
                draft,
                dry_run,
                format,
            })
            .await?;
            anyhow::Ok(())
        }),
        Some(Command::Drafts {
            action,
            account,
            format,
        }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            match action {
                Some(crate::cli::DraftsAction::Reply {
                    message_id,
                    all,
                    dry_run,
                    ..
                }) => {
                    commands::mutations::drafts_reply(message_id, all, dry_run, account, format)
                        .await?;
                }
                Some(crate::cli::DraftsAction::Audience {
                    draft_id,
                    all,
                    expected_revision,
                    dry_run,
                    ..
                }) => {
                    commands::mutations::drafts_audience(
                        draft_id,
                        all,
                        expected_revision,
                        dry_run,
                        account,
                        format,
                    )
                    .await?;
                }
                None | Some(crate::cli::DraftsAction::List) => {
                    commands::mutations::drafts(account, format).await?;
                }
                Some(crate::cli::DraftsAction::Scheduled) => {
                    commands::mutations::drafts_scheduled(account, format).await?;
                }
                Some(crate::cli::DraftsAction::Recover) => {
                    commands::mutations::drafts_recover(account, format).await?;
                }
                Some(crate::cli::DraftsAction::Resume { draft_id }) => {
                    commands::mutations::drafts_resume(draft_id, account).await?;
                }
                Some(crate::cli::DraftsAction::Delete { draft_id, dry_run }) => {
                    commands::mutations::drafts_discard(draft_id, account, dry_run, format).await?;
                }
                Some(crate::cli::DraftsAction::Push { draft_id, dry_run }) => {
                    commands::mutations::drafts_push(draft_id, account, dry_run, format).await?;
                }
                Some(crate::cli::DraftsAction::SyncStatus { draft_id }) => {
                    commands::mutations::drafts_sync_status(draft_id, account, format).await?;
                }
                Some(crate::cli::DraftsAction::Retry { draft_id }) => {
                    commands::mutations::drafts_retry(draft_id, account, format).await?;
                }
                Some(crate::cli::DraftsAction::Resolve {
                    draft_id,
                    keep_local,
                    keep_remote,
                    expected_revision,
                    dry_run,
                }) => {
                    let _ = keep_remote;
                    commands::mutations::drafts_resolve(
                        draft_id,
                        keep_local,
                        expected_revision,
                        dry_run,
                        account,
                        format,
                    )
                    .await?;
                }
                Some(crate::cli::DraftsAction::Attach {
                    draft_id,
                    files,
                    expected_revision,
                    dry_run,
                }) => {
                    commands::draft_attachments::attach(
                        draft_id,
                        files,
                        expected_revision,
                        dry_run,
                        account,
                        format,
                    )
                    .await?;
                }
                Some(crate::cli::DraftsAction::Edit {
                    draft_id,
                    to,
                    cc,
                    bcc,
                    subject,
                    body,
                    body_stdin,
                    from,
                    attach,
                    dry_run,
                }) => {
                    commands::mutations::drafts_edit(crate::cli::DraftsEditOptions {
                        draft_id,
                        account,
                        to,
                        cc,
                        bcc,
                        subject,
                        body,
                        body_stdin,
                        from,
                        attach,
                        dry_run,
                        format,
                    })
                    .await?;
                }
            }
            anyhow::Ok(())
        }),
        Some(Command::SendOutcome {
            recover_known_not_submitted,
            dry_run,
            expected_evidence_sha256,
            expected_workspace,
            operation_id,
            account,
            format,
        }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            if recover_known_not_submitted {
                commands::mutations::recover_send_outcome(
                    operation_id,
                    account,
                    format,
                    expected_workspace
                        .map(|value| serde_json::from_str(&value))
                        .transpose()?,
                    dry_run,
                    expected_evidence_sha256,
                )
                .await?;
                return Ok(());
            }
            commands::mutations::send_outcome(
                operation_id,
                account,
                format,
                expected_workspace
                    .map(|value| serde_json::from_str(&value))
                    .transpose()?,
            )
            .await?;
            anyhow::Ok(())
        }),
        Some(Command::Send {
            expected_workspace,
            expected_revision,
            operation_id,
            draft_id,
            account,
            dry_run,
            format,
            at,
            remind_after,
            check,
            override_safety,
            no_llm,
        }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            if check {
                commands::mutations::check_send(draft_id, account, format, no_llm).await?;
            } else if let Some(when) = at {
                commands::mutations::schedule_send(
                    draft_id,
                    account,
                    when,
                    expected_revision,
                    expected_workspace
                        .map(|value| serde_json::from_str(&value))
                        .transpose()?,
                )
                .await?;
            } else {
                commands::mutations::send_draft(
                    draft_id,
                    account,
                    dry_run,
                    format,
                    override_safety,
                    remind_after,
                    commands::mutations::SavedSendReview {
                        expected_workspace: expected_workspace
                            .map(|value| serde_json::from_str(&value))
                            .transpose()?,
                        expected_revision,
                        operation_id,
                    },
                )
                .await?;
            }
            anyhow::Ok(())
        }),
        Some(Command::Unsend { draft_id, account }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::mutations::cancel_scheduled_send(draft_id, account).await?;
            anyhow::Ok(())
        }),
        Some(Command::Archive {
            message_ids,
            search,
            account,
            yes,
            dry_run,
            format,
            async_job,
            bulk,
        }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            if bulk.all {
                commands::mutations::bulk_all(commands::mutations::BulkAllRun::from_flags(
                    commands::mutations::BulkAction::Archive,
                    search,
                    account,
                    yes,
                    dry_run,
                    format,
                    &bulk,
                )?)
                .await?;
            } else {
                commands::mutations::archive(
                    message_ids,
                    search,
                    account,
                    yes,
                    dry_run,
                    format,
                    async_job,
                )
                .await?;
            }
            anyhow::Ok(())
        }),
        Some(Command::Undo {
            mutation_id,
            dry_run,
            format,
        }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::mutations::undo(mutation_id, dry_run, format).await?;
            anyhow::Ok(())
        }),
        Some(Command::ArchiveOperation {
            operation_id,
            submit,
            format,
        }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::mutations::archive_operation(operation_id, submit, format).await?;
            anyhow::Ok(())
        }),
        Some(Command::Jobs { job_id, format }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::mutations::jobs(job_id, format).await?;
            anyhow::Ok(())
        }),
        Some(Command::ReadArchive {
            message_ids,
            search,
            account,
            yes,
            dry_run,
            format,
            async_job,
            bulk,
        }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            if bulk.all {
                commands::mutations::bulk_all(commands::mutations::BulkAllRun::from_flags(
                    commands::mutations::BulkAction::ReadArchive,
                    search,
                    account,
                    yes,
                    dry_run,
                    format,
                    &bulk,
                )?)
                .await?;
            } else {
                commands::mutations::read_archive(
                    message_ids,
                    search,
                    account,
                    yes,
                    dry_run,
                    format,
                    async_job,
                )
                .await?;
            }
            anyhow::Ok(())
        }),
        Some(Command::Route {
            message_ids,
            search,
            account,
            to_label,
            from_queue_label,
            archive,
            yes,
            dry_run,
            format,
        }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::mutations::route(
                message_ids,
                search,
                account,
                to_label,
                from_queue_label,
                archive,
                yes,
                dry_run,
                format,
            )
            .await?;
            anyhow::Ok(())
        }),
        Some(Command::Trash {
            message_ids,
            search,
            account,
            yes,
            dry_run,
            format,
            async_job,
        }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::mutations::trash(
                message_ids,
                search,
                account,
                yes,
                dry_run,
                format,
                async_job,
            )
            .await?;
            anyhow::Ok(())
        }),
        Some(Command::Spam {
            message_ids,
            search,
            account,
            yes,
            dry_run,
            format,
            async_job,
        }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::mutations::spam(
                message_ids,
                search,
                account,
                yes,
                dry_run,
                format,
                async_job,
            )
            .await?;
            anyhow::Ok(())
        }),
        Some(Command::Star {
            message_ids,
            search,
            account,
            yes,
            dry_run,
            format,
            async_job,
        }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::mutations::star(
                message_ids,
                search,
                account,
                yes,
                dry_run,
                format,
                async_job,
            )
            .await?;
            anyhow::Ok(())
        }),
        Some(Command::Unstar {
            message_ids,
            search,
            account,
            yes,
            dry_run,
            format,
            async_job,
        }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::mutations::unstar(
                message_ids,
                search,
                account,
                yes,
                dry_run,
                format,
                async_job,
            )
            .await?;
            anyhow::Ok(())
        }),
        Some(Command::MarkRead {
            message_ids,
            search,
            account,
            yes,
            dry_run,
            format,
            async_job,
        }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::mutations::mark_read(
                message_ids,
                search,
                account,
                yes,
                dry_run,
                format,
                async_job,
            )
            .await?;
            anyhow::Ok(())
        }),
        Some(Command::Unread {
            message_ids,
            search,
            account,
            yes,
            dry_run,
            format,
            async_job,
        }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::mutations::unread(
                message_ids,
                search,
                account,
                yes,
                dry_run,
                format,
                async_job,
            )
            .await?;
            anyhow::Ok(())
        }),
        Some(Command::Label {
            name,
            message_ids,
            search,
            account,
            yes,
            dry_run,
            format,
            async_job,
            bulk,
        }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            if bulk.all {
                commands::mutations::bulk_all(commands::mutations::BulkAllRun::from_flags(
                    commands::mutations::BulkAction::Label(name),
                    search,
                    account,
                    yes,
                    dry_run,
                    format,
                    &bulk,
                )?)
                .await?;
            } else {
                commands::mutations::label(
                    name,
                    message_ids,
                    search,
                    account,
                    yes,
                    dry_run,
                    format,
                    async_job,
                )
                .await?;
            }
            anyhow::Ok(())
        }),
        Some(Command::Unlabel {
            name,
            message_ids,
            search,
            account,
            yes,
            dry_run,
            format,
            async_job,
            bulk,
        }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            if bulk.all {
                commands::mutations::bulk_all(commands::mutations::BulkAllRun::from_flags(
                    commands::mutations::BulkAction::Unlabel(name),
                    search,
                    account,
                    yes,
                    dry_run,
                    format,
                    &bulk,
                )?)
                .await?;
            } else {
                commands::mutations::unlabel(
                    name,
                    message_ids,
                    search,
                    account,
                    yes,
                    dry_run,
                    format,
                    async_job,
                )
                .await?;
            }
            anyhow::Ok(())
        }),
        Some(Command::Keywords {
            message_id,
            set,
            add,
            remove,
            clear,
            format,
        }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::keywords::run(message_id, set, add, remove, clear, format).await?;
            anyhow::Ok(())
        }),
        Some(Command::MoveMsg {
            label,
            message_ids,
            search,
            account,
            yes,
            dry_run,
            format,
            async_job,
        }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::mutations::move_msg(
                label,
                message_ids,
                search,
                account,
                yes,
                dry_run,
                format,
                async_job,
            )
            .await?;
            anyhow::Ok(())
        }),
        Some(Command::Snooze {
            message_ids,
            until,
            search,
            account,
            yes,
            dry_run,
            format,
        }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::mutations::snooze(message_ids, until, search, account, yes, dry_run, format)
                .await?;
            anyhow::Ok(())
        }),
        Some(Command::Unsnooze {
            message_ids,
            account,
            all,
            dry_run,
            format,
        }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::mutations::unsnooze(message_ids, account, all, dry_run, format).await?;
            anyhow::Ok(())
        }),
        Some(Command::Snoozed { account, format }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::mutations::snoozed(account, format).await?;
            anyhow::Ok(())
        }),
        Some(Command::Unsubscribe {
            message_ids,
            yes,
            search,
            account,
            dry_run,
            purge,
            archive_on_no_method,
            keep_mail,
            preview_token,
            format,
        }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::mutations::unsubscribe(
                message_ids,
                yes,
                search,
                account,
                dry_run,
                purge,
                archive_on_no_method,
                keep_mail,
                preview_token,
                format,
            )
            .await?;
            anyhow::Ok(())
        }),
        Some(Command::Open {
            message_id,
            search,
            account,
            first,
            limit,
            yes,
        }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            commands::mutations::open_in_browser(message_id, search, account, first, limit, yes)
                .await?;
            anyhow::Ok(())
        }),
        Some(Command::Attachments { action }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            match action {
                cli::AttachmentAction::InlineBytes {
                    message_id,
                    source,
                    offset,
                    length,
                    format,
                } => {
                    commands::mutations::inline_image_bytes(
                        message_id, source, offset, length, format,
                    )
                    .await?;
                }
                cli::AttachmentAction::List {
                    message_id,
                    search,
                    account,
                    first,
                    limit,
                    format,
                } => {
                    commands::mutations::attachments_list(
                        message_id, search, account, first, limit, format,
                    )
                    .await?;
                }
                cli::AttachmentAction::Download {
                    message_id,
                    account,
                    index,
                    dir,
                    format,
                } => {
                    commands::mutations::attachments_download(
                        message_id, account, index, dir, format,
                    )
                    .await?;
                }
                cli::AttachmentAction::OpenAttachment {
                    message_id,
                    account,
                    index,
                    format,
                } => {
                    commands::mutations::attachments_open(message_id, account, index, format)
                        .await?;
                }
            }
            anyhow::Ok(())
        }),
        Some(Command::Invite { action }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            match action {
                cli::InviteAction::Show {
                    message_id,
                    account,
                    format,
                } => {
                    commands::invites::show(message_id, account, format).await?;
                }
                cli::InviteAction::Reply {
                    message_id,
                    account,
                    action,
                    dry_run,
                    format,
                } => {
                    commands::invites::reply(message_id, account, action.into(), dry_run, format)
                        .await?;
                }
            }
            anyhow::Ok(())
        }),
        Some(Command::Invites { action }) => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            match action {
                cli::InvitesAction::List {
                    limit,
                    account,
                    format,
                } => {
                    commands::invites::list(limit, account, format).await?;
                }
                cli::InvitesAction::Backfill { account, format } => {
                    commands::invites::backfill(account, format).await?;
                }
                cli::InvitesAction::Events {
                    limit,
                    since_utc,
                    account,
                    format,
                } => {
                    commands::invites::list_events(limit, since_utc, account, format).await?;
                }
                cli::InvitesAction::Ics {
                    message_id,
                    out,
                    account,
                    format,
                } => {
                    commands::invites::export_ics(message_id, out, account, format).await?;
                }
                cli::InvitesAction::Caldav { action } => match action {
                    cli::CalDavAction::Status { format } => {
                        commands::invites::caldav_status(format).await?;
                    }
                    cli::CalDavAction::Events {
                        start_utc,
                        end_utc,
                        limit,
                        format,
                    } => {
                        commands::invites::caldav_events(start_utc, end_utc, limit, format).await?;
                    }
                    cli::CalDavAction::Connect {
                        url,
                        username,
                        format,
                    } => {
                        commands::invites::caldav_connect(url, username, format).await?;
                    }
                    cli::CalDavAction::Disconnect { format } => {
                        commands::invites::caldav_disconnect(format).await?;
                    }
                    cli::CalDavAction::Push {
                        message_id,
                        dry_run,
                        force,
                        account,
                        format,
                    } => {
                        commands::invites::caldav_push(message_id, dry_run, force, account, format)
                            .await?;
                    }
                    cli::CalDavAction::Delete {
                        message_id,
                        dry_run,
                        force,
                        account,
                        format,
                    } => {
                        commands::invites::caldav_delete(
                            message_id, dry_run, force, account, format,
                        )
                        .await?;
                    }
                },
            }
            anyhow::Ok(())
        }),

        None => boxed(move || async move {
            crate::server::ensure_daemon_running().await?;
            crate::server::ensure_daemon_supports_tui().await?;
            mxr_tui::run().await?;
            anyhow::Ok(())
        }),
    };
    command.await?;

    mxr_sdk::remote_connection::finish_cleanup().await;
    Ok(())
}

pub fn init_tracing(foreground: bool) -> anyhow::Result<()> {
    use tracing_subscriber::prelude::*;
    use tracing_subscriber::{fmt, EnvFilter};

    let config = mxr_config::load_config()
        .map(|config| config.logging)
        .unwrap_or_default();
    let configured_level = &config.level;
    let env_filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| {
        EnvFilter::try_new(format!(
            "mxr={configured_level},mxr_cli={configured_level},sqlx::query=warn,sqlx::pool::acquire=warn"
        ))
        .unwrap_or_else(|_| {
            EnvFilter::new("mxr=info,mxr_cli=info,sqlx::query=warn,sqlx::pool::acquire=warn")
        })
    });

    let log_dir = mxr_config::data_dir().join("logs");
    let file = mxr_config::logging::LogWriter::new(log_dir, config, foreground)?;

    let file_layer = fmt::layer()
        .json()
        .with_current_span(true)
        .with_span_list(true)
        .with_writer(file)
        .with_ansi(false);

    tracing_subscriber::registry()
        .with(env_filter)
        .with(tracing_subscriber::filter::filter_fn(
            safe_dependency_metadata,
        ))
        .with(file_layer)
        .init();

    Ok(())
}

fn tracing_stderr_allowed(command: &Option<Command>) -> bool {
    match command {
        None | Some(Command::Demo { .. } | Command::Logs { .. }) => false,
        Some(Command::Daemon {
            foreground,
            stdio,
            action,
            ..
        }) => *foreground && !stdio && !matches!(action, Some(DaemonAction::DialStdio)),
        _ => true,
    }
}

fn safe_dependency_metadata(metadata: &tracing::Metadata<'_>) -> bool {
    safe_dependency_log(metadata.target(), metadata.level())
}

fn safe_dependency_log(target: &str, level: &tracing::Level) -> bool {
    !((target.starts_with("async_imap") || target.starts_with("tungstenite"))
        && level == &tracing::Level::TRACE)
}

#[cfg(test)]
mod tracing_tests {
    use super::{safe_dependency_log, safe_dependency_metadata};
    use std::sync::{Arc, Mutex};
    use tracing_subscriber::layer::SubscriberExt;

    #[derive(Clone, Default)]
    struct Buffer(Arc<Mutex<Vec<u8>>>);

    impl std::io::Write for Buffer {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for Buffer {
        type Writer = Self;

        fn make_writer(&'a self) -> Self::Writer {
            self.clone()
        }
    }

    fn contents(buffer: &Buffer) -> String {
        String::from_utf8(buffer.0.lock().unwrap().clone()).expect("valid UTF-8 log output")
    }

    #[test]
    fn blocks_wire_traces_before_both_sinks_without_hiding_safe_logs() {
        let file = Buffer::default();
        let stdout = Buffer::default();
        let subscriber = tracing_subscriber::registry()
            .with(tracing_subscriber::filter::filter_fn(
                safe_dependency_metadata,
            ))
            .with(
                tracing_subscriber::fmt::layer()
                    .json()
                    .with_writer(file.clone())
                    .with_ansi(false),
            )
            .with(
                tracing_subscriber::fmt::layer()
                    .with_writer(stdout.clone())
                    .with_ansi(false),
            );

        tracing::subscriber::with_default(subscriber, || {
            tracing::trace!(target: "tungstenite::handshake::client", credential = "SYNTHETIC_MAIL_SECRET");
            tracing::trace!(target: "tungstenite::protocol::frame", payload = "SYNTHETIC_MAIL_BODY");
            tracing::trace!(target: "async_imap::imap_stream", command = "SYNTHETIC_IMAP_SECRET");
            tracing::trace!(target: "mxr::sync", event = "safe trace");
            tracing::debug!(target: "tungstenite::handshake::client", event = "safe debug");
        });

        for output in [contents(&file), contents(&stdout)] {
            assert!(!output.contains("SYNTHETIC_MAIL_SECRET"));
            assert!(!output.contains("SYNTHETIC_MAIL_BODY"));
            assert!(!output.contains("SYNTHETIC_IMAP_SECRET"));
            assert!(output.contains("safe trace"));
            assert!(output.contains("safe debug"));
        }

        assert!(!safe_dependency_log(
            "async_imap::imap_stream",
            &tracing::Level::TRACE
        ));
        assert!(!safe_dependency_log(
            "tungstenite::handshake::client",
            &tracing::Level::TRACE
        ));
        assert!(!safe_dependency_log(
            "tungstenite::protocol::frame",
            &tracing::Level::TRACE
        ));
        assert!(safe_dependency_log(
            "async_imap::imap_stream",
            &tracing::Level::DEBUG
        ));
        assert!(safe_dependency_log(
            "tungstenite::handshake::client",
            &tracing::Level::DEBUG
        ));
        assert!(safe_dependency_log("mxr::sync", &tracing::Level::TRACE));
    }
}
