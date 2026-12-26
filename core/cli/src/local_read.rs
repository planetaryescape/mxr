//! `mxr --local-read`: run one read command with no mail change, no provider
//! or network contact, no model call and nothing sent or exported.
//!
//! Two layers hold the guarantee. [`check`] refuses, before anything runs,
//! every command that could act outside the daemon (an editor, a file, a
//! browser, a server, daemon control, a loop that never ends). The command's
//! daemon connection (`IpcClient::connect`) then sends `RestrictToLocalReads`,
//! and the daemon refuses each request that is not a strict local read
//! (`crate::handler::local_read`). The daemon autostart probes keep their own
//! unrestricted connection, so a missing or mismatched daemon still starts or
//! restarts as it does without the flag.

use crate::cli::{Command, CountArgs, SearchArgs, SearchModeArg};
use std::sync::atomic::{AtomicBool, Ordering};

static ENABLED: AtomicBool = AtomicBool::new(false);

pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

/// Refuse `command` unless it is a local read, then turn the mode on for
/// every later daemon connection in this process. A search or count with no
/// `--mode` runs lexically, because the daemon refuses the semantic modes:
/// their first query can download an embedding model.
pub fn enter(command: &mut Option<Command>) -> anyhow::Result<()> {
    check(command.as_ref())?;
    if let Some(Command::Search(SearchArgs { mode, .. }) | Command::Count(CountArgs { mode, .. })) =
        command
    {
        mode.get_or_insert(SearchModeArg::Lexical);
    }
    mxr_sdk::remote_connection::suspend_cleanup();
    ENABLED.store(true, Ordering::Relaxed);
    Ok(())
}

pub fn check(command: Option<&Command>) -> anyhow::Result<()> {
    match refusal(command) {
        None => Ok(()),
        Some(reason) => anyhow::bail!("mxr --local-read refused this command: {reason}"),
    }
}

const NOT_COVERED: &str = "local-read mode does not cover it; run it without --local-read";

fn refusal(command: Option<&Command>) -> Option<&'static str> {
    let Some(command) = command else {
        return Some("it opens the terminal UI; name a read command");
    };
    match command {
        Command::Status { watch: true, .. } => Some("--watch never ends"),
        Command::Status { .. } => None,
        Command::Sync {
            status: true,
            wait: false,
            all: false,
            dry_run: false,
            ..
        } => None,
        Command::Sync { .. } => Some("only `sync --status` is a local read"),
        Command::Search(SearchArgs { triage: true, .. }) => Some("--triage calls a model"),
        Command::Search(_)
        | Command::Count(_)
        | Command::Thread { .. }
        | Command::Threads { .. }
        | Command::Headers { .. }
        | Command::Now { .. }
        | Command::Owed { .. }
        | Command::Snoozed { .. }
        | Command::Version => None,
        Command::Arrivals { action: None, .. }
        | Command::Desk { action: None, .. }
        | Command::Todo { action: None, .. }
        | Command::Updates { action: None, .. }
        | Command::Messages { action: None, .. }
        | Command::Labels { action: None, .. }
        | Command::Drafts { action: None, .. } => None,
        Command::Arrivals { .. }
        | Command::Desk { .. }
        | Command::Todo { .. }
        | Command::Updates { .. }
        | Command::Messages { .. }
        | Command::Labels { .. }
        | Command::Drafts { .. } => {
            Some("only the read view of this command runs in local-read mode; drop the subcommand")
        }
        Command::Connect { .. }
        | Command::Serve { .. }
        | Command::Daemon { .. }
        | Command::Restart
        | Command::Mcp { .. }
        | Command::Web { .. }
        | Command::Setup { .. }
        | Command::Demo { .. }
        | Command::Reset { .. }
        | Command::Recovery { .. }
        | Command::Backup { .. }
        | Command::Burn { .. }
        | Command::Config { .. }
        | Command::Completions { .. } => Some("it controls mxr itself, not mail"),
        Command::Compose { .. }
        | Command::Reply { .. }
        | Command::ReplyAll { .. }
        | Command::Forward { .. }
        | Command::Draft { .. }
        | Command::DraftAssist { .. }
        | Command::Send { .. }
        | Command::Unsend { .. }
        | Command::SendOutcome { .. } => Some("it writes or sends mail"),
        Command::Export { .. }
        | Command::BugReport { .. }
        | Command::Open { .. }
        | Command::Attachments { .. } => Some("it writes a file or opens another program"),
        Command::Events { .. } | Command::Logs { .. } | Command::Notify { .. } => {
            Some("it can wait for new events without end")
        }
        Command::Triage { .. }
        | Command::Cat { .. }
        | Command::ThreadPreview { .. }
        | Command::Saved { .. }
        | Command::Replies { .. }
        | Command::Summarize { .. }
        | Command::Classify { .. }
        | Command::Screener { .. }
        | Command::Sender { .. }
        | Command::Profile { .. }
        | Command::Relationships { .. }
        | Command::Expert { .. }
        | Command::SuggestRecipients { .. }
        | Command::Whois { .. }
        | Command::Briefing { .. }
        | Command::Cadence { .. }
        | Command::SendTime { .. }
        | Command::Time { .. }
        | Command::Decisions { .. }
        | Command::Ask { .. }
        | Command::Code { .. }
        | Command::Move { .. }
        | Command::Corrections { .. }
        | Command::Reading { .. }
        | Command::PaperTrail { .. }
        | Command::Sweep { .. }
        | Command::Pin { .. }
        | Command::Unpin { .. }
        | Command::Why { .. }
        | Command::Commitments { .. }
        | Command::Voice { .. }
        | Command::Humanize { .. }
        | Command::Snippets { .. }
        | Command::Records { .. }
        | Command::Keys { .. }
        | Command::Modes { .. }
        | Command::Deliveries { .. }
        | Command::Signatures { .. }
        | Command::Remind { .. }
        | Command::Semantic { .. }
        | Command::Assistant { .. }
        | Command::Llm { .. }
        | Command::Chimes { .. }
        | Command::Subscriptions { .. }
        | Command::Senders { .. }
        | Command::Storage { .. }
        | Command::Contacts { .. }
        | Command::Wrapped { .. }
        | Command::ResponseTime { .. }
        | Command::Stale { .. }
        | Command::Activity { .. }
        | Command::History { .. }
        | Command::Accounts { .. }
        | Command::Apps { .. }
        | Command::Doctor { .. }
        | Command::Categories { .. }
        | Command::Rules { .. }
        | Command::Archive { .. }
        | Command::ArchiveOperation { .. }
        | Command::ReadArchive { .. }
        | Command::Route { .. }
        | Command::Trash { .. }
        | Command::Spam { .. }
        | Command::Star { .. }
        | Command::Unstar { .. }
        | Command::MarkRead { .. }
        | Command::Unread { .. }
        | Command::Label { .. }
        | Command::Unlabel { .. }
        | Command::Keywords { .. }
        | Command::MoveMsg { .. }
        | Command::Undo { .. }
        | Command::Jobs { .. }
        | Command::Snooze { .. }
        | Command::Unsnooze { .. }
        | Command::Unsubscribe { .. }
        | Command::Invite { .. }
        | Command::Invites { .. } => Some(NOT_COVERED),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::Cli;
    use clap::Parser;

    fn parse(args: &[&str]) -> Cli {
        let cli = Cli::try_parse_from(std::iter::once("mxr").chain(args.iter().copied()))
            .expect("test arguments parse");
        assert!(cli.local_read, "{args:?} must set --local-read");
        cli
    }

    #[test]
    fn the_reads_a_bot_runs_pass_the_gate() {
        for args in [
            &["--local-read", "status"][..],
            &["--local-read", "status", "--freshness"],
            &["--local-read", "sync", "--status"],
            &["--local-read", "arrivals"],
            &["--local-read", "todo"],
            &["--local-read", "desk", "--gists"],
            &["--local-read", "now"],
            &["--local-read", "search", "invoice"],
        ] {
            assert!(
                check(parse(args).command.as_ref()).is_ok(),
                "{args:?} must pass"
            );
        }
    }

    #[test]
    fn commands_that_act_outside_the_daemon_are_refused() {
        for args in [
            &["--local-read"][..],
            &["--local-read", "status", "--watch"],
            &["--local-read", "sync"],
            &["--local-read", "sync", "--status", "--wait"],
            &["--local-read", "compose", "--to", "a@example.com"],
            &["--local-read", "export", "thread-id"],
            &["--local-read", "config"],
            &["--local-read", "daemon", "stop", "--dry-run"],
            &["--local-read", "events"],
            &["--local-read", "todo", "list"],
            &["--local-read", "archive", "message-id"],
            &["--local-read", "search", "invoice", "--triage"],
        ] {
            let error = check(parse(args).command.as_ref())
                .expect_err(&format!("{args:?} must be refused"));
            assert!(
                error.to_string().starts_with("mxr --local-read refused"),
                "{args:?}: {error}"
            );
        }
    }

    #[test]
    fn a_search_with_no_mode_runs_lexically() {
        let mut command = parse(&["--local-read", "search", "invoice"]).command;
        enter(&mut command).expect("search passes the gate");
        assert!(matches!(
            command,
            Some(Command::Search(SearchArgs {
                mode: Some(SearchModeArg::Lexical),
                ..
            }))
        ));
    }

    #[test]
    fn the_flag_must_come_before_the_command() {
        assert!(Cli::try_parse_from(["mxr", "status", "--local-read"]).is_err());
    }
}
