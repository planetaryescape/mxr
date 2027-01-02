#![cfg_attr(
    test,
    expect(
        clippy::panic,
        clippy::unwrap_used,
        reason = "CLI parser tests use panic and unwrap for direct assertion failures"
    )
)]

mod assistant_args;
mod mutation_args;
mod search_args;

pub use assistant_args::*;
pub use mutation_args::*;
pub use search_args::*;

use clap::{builder::PossibleValue, Parser, Subcommand, ValueEnum};
use std::path::PathBuf;

#[derive(Parser)]
#[command(
    name = "mxr",
    about = "Terminal email client (pronounced \"Mixer\")",
    version = concat!(env!("CARGO_PKG_VERSION"), " (Mixer)"),
)]
pub struct Cli {
    /// Run one read command that changes no mail and sends nothing
    ///
    /// No mail change, no provider or network contact, no model call and
    /// nothing sent or exported. mxr may still update its own local records,
    /// such as seen markers. The daemon refuses every other request. On a
    /// paired client, the host refuses them. Put it before the command.
    #[arg(long)]
    pub local_read: bool,
    #[command(subcommand)]
    pub command: Option<Command>,
}

#[derive(Subcommand)]
pub enum McpCommand {
    /// Serve MCP over stdio
    Serve,
}

#[derive(Subcommand)]
pub enum DaemonAction {
    /// Preview stopping the local daemon; hosted profiles retain stopped intent across reboot.
    Stop {
        #[arg(long, conflicts_with = "confirm")]
        dry_run: bool,
        #[arg(long)]
        confirm: bool,
    },
    /// Pipe raw bytes between stdin/stdout and the local daemon's Unix
    /// socket (the Docker `connhelper` model). Lets any transport that can
    /// exec a process and pipe stdio reach the daemon — for example
    /// `ssh -T host mxr daemon dial-stdio` or
    /// `docker exec -i <container> mxr daemon dial-stdio`. The caller still
    /// needs local Unix-socket access on the daemon's machine, so this adds
    /// no new trust surface.
    ///
    /// Same-machine assumptions degrade over remote links: the `$EDITOR`
    /// compose flow, attachment paths, and daemon autostart all target the
    /// daemon's host, not your terminal. Intended for scripting and agent use.
    #[command(name = "dial-stdio")]
    DialStdio,
}

#[derive(Subcommand)]
pub enum RecoveryAction {
    /// Show the restored profile's held drafts and retired intentions.
    Status {
        #[arg(long, value_enum)]
        format: Option<OutputFormat>,
    },
    /// Preview activation, or activate after confirming the source owner is stopped.
    Activate {
        #[arg(long)]
        source_owner_stopped: bool,
        /// Owner JSON returned by `mxr recovery status` or its preview.
        #[arg(long, value_name = "JSON")]
        expected_workspace: String,
        #[arg(long)]
        confirm: bool,
        #[arg(long, value_enum)]
        format: Option<OutputFormat>,
    },
    /// Preview preparing a fresh draft from a held original, or confirm it.
    PrepareDraft {
        draft_id: String,
        #[arg(long)]
        expected_revision: i64,
        /// Owner JSON returned by `mxr recovery status` or the preview.
        #[arg(long, value_name = "JSON")]
        expected_workspace: String,
        #[arg(long)]
        confirm: bool,
        #[arg(long, value_enum)]
        format: Option<OutputFormat>,
    },
}

#[derive(Subcommand)]
pub enum BackupAction {
    /// Preview or create a stopped-profile backup.
    Create {
        #[arg(long)]
        source_data: PathBuf,
        /// Explicit non-secret account settings file. Omit to use DB settings only.
        #[arg(long)]
        source_config: Option<PathBuf>,
        #[arg(long)]
        output: PathBuf,
        #[arg(long)]
        confirm: bool,
    },
    /// Validate and describe a backup without restoring it.
    Inspect { bundle: PathBuf },
    /// Preview or restore into a new, empty profile.
    Restore {
        bundle: PathBuf,
        #[arg(long)]
        destination: PathBuf,
        #[arg(long)]
        confirm: bool,
    },
}

#[derive(Subcommand)]
pub enum ServeAction {
    /// Show the address, what waits for approval, and who can read this mail
    Status,
    /// Share the mail on this computer with your other devices over Tailscale
    Setup {
        /// HTTPS address to use; found from Tailscale when omitted
        #[arg(long)]
        public_origin: Option<String>,
        /// Local port for the mail service; a free one is chosen when omitted
        #[arg(long)]
        listen: Option<std::net::SocketAddr>,
        /// Show what would change, and change nothing
        #[arg(long, conflicts_with = "confirm")]
        dry_run: bool,
        /// Go ahead without asking
        #[arg(long)]
        confirm: bool,
    },
    /// Show a link and QR code that signs in one phone or browser
    Link,
    /// Let in a computer or browser that is waiting
    Approve {
        /// Check code, name or id of the request; asked for when omitted
        request: Option<String>,
        /// Show the request, and change nothing
        #[arg(long, conflicts_with = "confirm")]
        dry_run: bool,
        /// Approve without asking; compare the check code first
        #[arg(long)]
        confirm: bool,
    },
    /// Turn away a computer or browser that is waiting
    Reject {
        /// Check code, name or id of the request; asked for when omitted
        request: Option<String>,
        /// Show the request, and change nothing
        #[arg(long, conflicts_with = "confirm")]
        dry_run: bool,
        /// Reject without asking
        #[arg(long)]
        confirm: bool,
    },
    /// List the computers, browsers and access keys that can read this mail, or remove one
    #[command(visible_alias = "clients")]
    Devices {
        #[command(subcommand)]
        action: Option<ServeClientAction>,
    },
    /// Start sharing again after `mxr serve stop`
    Start {
        /// Show what would change, and change nothing
        #[arg(long, conflicts_with = "confirm")]
        dry_run: bool,
        /// Go ahead without asking
        #[arg(long)]
        confirm: bool,
    },
    /// Stop sharing; mail on this computer keeps working
    Stop {
        /// Also stop mxr on this computer, so it no longer syncs mail
        #[arg(long)]
        all: bool,
        /// Show what would change, and change nothing
        #[arg(long, conflicts_with = "confirm")]
        dry_run: bool,
        /// Go ahead without asking
        #[arg(long)]
        confirm: bool,
    },
    #[command(hide = true)]
    Supervised,
    /// List or approve computers that are waiting, by request id
    Pair {
        #[command(subcommand)]
        action: ServePairAction,
    },
    /// Create, list or revoke access keys, which sign in a browser without this computer
    Key {
        #[command(subcommand)]
        action: ServeKeyAction,
    },
}
#[derive(Subcommand)]
pub enum ServePairAction {
    /// List computers that are waiting
    List,
    /// Preview by default; compare the challenge before --confirm
    Approve {
        /// Request id from `mxr serve pair list`
        request_id: String,
        /// Show the request, and change nothing
        #[arg(long, conflicts_with = "confirm")]
        dry_run: bool,
        /// Approve the request
        #[arg(long)]
        confirm: bool,
    },
}
#[derive(Subcommand)]
pub enum ServeClientAction {
    /// Sign a device out and end its access; mail stays on this computer
    #[command(visible_alias = "revoke")]
    Remove {
        /// Name or id from `mxr serve devices`; asked for when omitted
        device: Option<String>,
        /// Show the device, and change nothing
        #[arg(long, conflicts_with = "confirm")]
        dry_run: bool,
        /// Remove it without asking
        #[arg(long)]
        confirm: bool,
    },
    /// Give a connected computer or access key more access
    #[command(group(clap::ArgGroup::new("grants").required(true).multiple(true).args(["allow_send", "allow_triage", "allow_ai", "allow_admin"])))]
    Grant {
        /// Name or id from `mxr serve devices`
        device: String,
        #[arg(long, help = "Allow drafts, attachments and reviewed sends")]
        allow_send: bool,
        #[arg(
            long,
            help = "Allow mail organization, modes, todos and host views such as Analytics changes"
        )]
        allow_triage: bool,
        #[arg(
            long,
            help = "Allow summaries, drafting help and other mail intelligence"
        )]
        allow_ai: bool,
        #[arg(
            long,
            help = "Allow managing devices, access keys and mail accounts, choosing who answers in Ask, semantic indexing, and redacting or pausing the activity log. Only grant this to a device you fully trust"
        )]
        allow_admin: bool,
        /// Show the new access, and change nothing
        #[arg(long, conflicts_with = "confirm")]
        dry_run: bool,
        /// Go ahead without asking
        #[arg(long)]
        confirm: bool,
    },
}
#[derive(Subcommand)]
pub enum ServeKeyAction {
    /// Create an access key; it is shown once
    Create {
        /// Name shown in `mxr serve devices`
        #[arg(long, default_value = "Web access")]
        name: String,
        /// Allow reading only
        #[arg(long)]
        read_only: bool,
        /// Leave out drafts and sending
        #[arg(long, conflicts_with = "read_only")]
        no_send: bool,
        /// Leave out organizing mail
        #[arg(long, conflicts_with = "read_only")]
        no_triage: bool,
        /// Leave out summaries and writing help
        #[arg(long, conflicts_with = "read_only")]
        no_ai: bool,
        #[arg(
            long,
            conflicts_with = "read_only",
            help = "Also allow adding passkeys, managing devices, access keys and mail accounts, choosing who answers in Ask, semantic indexing, and redacting or pausing the activity log. Off by default; only grant this to a device you fully trust"
        )]
        allow_admin: bool,
    },
    /// List access keys
    List,
    /// Revoke an access key and sign out the browsers that used it
    Revoke {
        /// Name or id from `mxr serve key list`
        key: String,
        /// Show the key, and change nothing
        #[arg(long, conflicts_with = "confirm")]
        dry_run: bool,
        /// Revoke it without asking
        #[arg(long)]
        confirm: bool,
    },
}

#[derive(Subcommand)]
pub enum Command {
    /// Use the mail on another computer from this one, or go back to this computer's own mail
    Connect {
        /// Address of the computer that has your mail, as `mxr serve` shows it there
        url: Option<String>,
        /// Ask for drafts, attachments and sending; the default is read-only
        #[arg(long, conflicts_with_all = ["local", "status"])]
        allow_send: bool,
        /// Ask to organize mail, modes and todos
        #[arg(long, conflicts_with_all = ["local", "status"])]
        allow_triage: bool,
        /// Ask for summaries and writing help; the host's privacy settings still apply
        #[arg(long, conflicts_with_all = ["local", "status"])]
        allow_ai: bool,
        /// Name the host shows for this computer; the computer's own name when omitted
        #[arg(long)]
        name: Option<String>,
        /// Show which mailbox this computer uses, and whether it can reach it
        #[arg(long, conflicts_with_all = ["url", "local", "confirm"])]
        status: bool,
        /// Leave the other computer and use this computer's own mail
        #[arg(long, conflicts_with = "url")]
        local: bool,
        /// Drop the open request; the mailbox in use does not change
        #[arg(long, conflicts_with_all = ["url", "local", "status", "restart_pairing", "forget_cleanup", "allow_send", "allow_triage", "allow_ai"])]
        cancel_pairing: bool,
        /// Drop the open request and send a new one to this address
        #[arg(long, requires = "url", conflicts_with_all = ["local", "status", "forget_cleanup"])]
        restart_pairing: bool,
        /// Stop telling an old host that this computer has left; the host may still list it
        #[arg(long, conflicts_with_all = ["url", "local", "status", "allow_send", "allow_triage", "allow_ai"])]
        forget_cleanup: bool,
        /// Show what would change, and change nothing
        #[arg(long, conflicts_with = "confirm")]
        dry_run: bool,
        /// Go ahead without asking
        #[arg(long)]
        confirm: bool,
        /// Output format; plain text at a terminal, JSON otherwise
        #[arg(long, value_enum)]
        format: Option<OutputFormat>,
    },
    /// Share the mail on this computer with your other devices, and manage who can read it
    Serve {
        /// Run the gateway in this terminal instead of as a service
        #[arg(long)]
        foreground: bool,
        /// With --foreground: the HTTPS address the proxy serves; enables browser sign-in
        #[arg(long)]
        public_origin: Option<String>,
        /// With --foreground: local address to listen on
        #[arg(long, default_value = "127.0.0.1:18741")]
        listen: std::net::SocketAddr,
        /// With --foreground: show the settings, and start nothing
        #[arg(long)]
        dry_run: bool,
        #[command(subcommand)]
        action: Option<ServeAction>,
        /// Output format; plain text at a terminal, JSON otherwise
        #[arg(long, global = true)]
        format: Option<OutputFormat>,
    },
    /// Start the daemon explicitly
    Daemon {
        /// Daemon subcommand. Omit to start the daemon.
        #[command(subcommand)]
        action: Option<DaemonAction>,
        /// Run in foreground (for debugging / systemd)
        #[arg(long)]
        foreground: bool,
        /// Serve exactly one connection over stdin/stdout (LSP/inetd model) and
        /// exit when it closes. For agent embedding and socket-activation-style
        /// supervision. Frames own stdout; logs go to file only. Cannot run
        /// alongside a socket daemon.
        #[arg(long, conflicts_with = "foreground")]
        stdio: bool,
        /// Hidden instance marker used by daemon autostart to identify the child process.
        #[arg(long, hide = true)]
        instance: Option<String>,
        /// Disable the HTTP bridge for this daemon run, regardless of config.
        #[arg(long)]
        no_bridge: bool,
        /// Override the bridge port. Useful for tests and ephemeral bridges.
        #[arg(long)]
        bridge_port: Option<u16>,
    },
    /// Restart the daemon with the current binary
    Restart,
    /// Model Context Protocol server commands
    Mcp {
        #[command(subcommand)]
        action: McpCommand,
    },
    /// Search messages
    Search(SearchArgs),
    /// Classify search results as ACTION/FYI/ROUTINE using the cached summarizer verdict
    Triage {
        query: String,
        #[arg(long)]
        account: Option<String>,
        #[arg(long)]
        format: Option<OutputFormat>,
        #[arg(long, default_value = "50")]
        limit: Option<u32>,
        #[arg(long, value_enum)]
        mode: Option<SearchModeArg>,
        #[arg(long, value_enum)]
        sort: Option<TriageSortArg>,
        #[arg(long, value_enum)]
        verdict: Option<TriageVerdictArg>,
    },
    /// Count matching messages
    Count(CountArgs),
    /// Display a message. Pass a positional ID, pipe IDs on stdin, or
    /// resolve a list with `--search QUERY` (then `--first` for the
    /// most recent match or `--limit N` for the top N).
    Cat {
        /// Message ID (or omit when piping IDs / using --search).
        message_id: Option<String>,
        /// Resolve target(s) by query instead of a positional ID. Iterates
        /// over each match with a separator.
        #[arg(long, conflicts_with = "message_id")]
        search: Option<String>,
        #[arg(long)]
        account: Option<String>,
        /// Only display the most recent match (when --search is used).
        #[arg(long, requires = "search", conflicts_with = "limit")]
        first: bool,
        /// Cap the number of matches displayed (when --search is used).
        #[arg(long, requires = "search")]
        limit: Option<u32>,
        #[arg(long, value_enum)]
        view: Option<BodyViewArg>,
        #[arg(
            long,
            conflicts_with = "view",
            conflicts_with = "raw",
            conflicts_with = "html"
        )]
        assets: bool,
        #[arg(long, conflicts_with = "view")]
        raw: bool,
        #[arg(long, conflicts_with = "view")]
        html: bool,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
    /// Display a thread. Pass a positional ID, pipe IDs on stdin, or
    /// resolve a list with `--search QUERY` (deduplicated by thread).
    Thread {
        thread_id: Option<String>,
        #[arg(long, conflicts_with = "thread_id")]
        search: Option<String>,
        #[arg(long)]
        account: Option<String>,
        #[arg(long, requires = "search", conflicts_with = "limit")]
        first: bool,
        #[arg(long, requires = "search")]
        limit: Option<u32>,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
    /// Headline facts for up to 100 threads with no bodies: subject, the
    /// latest sender, date and snippet, message and unread counts, and
    /// whether any message has an attachment. Unknown ids are left out.
    ThreadPreview {
        #[arg(required = true, num_args = 1..=100)]
        thread_ids: Vec<String>,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
    /// List threads in date-descending order. Each returned thread
    /// includes its constituent message IDs (date-ascending). Filter
    /// by account or label; paginate with --limit/--offset.
    Threads {
        #[arg(long)]
        account: Option<String>,
        #[arg(long)]
        label: Option<String>,
        #[arg(long, default_value_t = 50)]
        limit: u32,
        #[arg(long, default_value_t = 0)]
        offset: u32,
        #[arg(long)]
        sort: Option<ThreadsSort>,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
    /// Export a thread or matching search results
    Export {
        thread_id: Option<String>,
        #[arg(long)]
        search: Option<String>,
        #[arg(long)]
        account: Option<String>,
        #[arg(long, default_value = "markdown")]
        format: String,
        #[arg(long)]
        output: Option<PathBuf>,
    },
    /// Show message headers. Pass a positional ID, pipe IDs on stdin,
    /// or resolve a list with `--search QUERY`.
    Headers {
        message_id: Option<String>,
        #[arg(long, conflicts_with = "message_id")]
        search: Option<String>,
        #[arg(long)]
        account: Option<String>,
        #[arg(long, requires = "search", conflicts_with = "limit")]
        first: bool,
        #[arg(long, requires = "search")]
        limit: Option<u32>,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
    /// Manage saved searches
    Saved {
        #[command(subcommand)]
        action: Option<SavedAction>,
        #[arg(long)]
        account: Option<String>,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
    /// Manage the reply-later queue
    Replies {
        #[command(subcommand)]
        action: Option<RepliesAction>,
        #[arg(long)]
        account: Option<String>,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
    /// Summarise an email thread using the configured LLM (Ollama, LM
    /// Studio, OpenAI, etc.). Requires `[llm] enabled = true` in config.
    /// Pass a positional thread ID or use `--search QUERY` plus `--first`
    /// (most recent match) or `--limit N` to summarize multiple threads
    /// in one go. Multi-summary output is separated by `--- THREAD_ID ---`.
    Summarize {
        /// Thread ID to summarise.
        thread_id: Option<String>,
        #[arg(long, conflicts_with = "thread_id")]
        search: Option<String>,
        #[arg(long)]
        account: Option<String>,
        /// Summarize only the most recent matching thread.
        #[arg(long, requires = "search", conflicts_with = "limit")]
        first: bool,
        /// Cap the number of threads summarized when --search is used.
        /// Each summary is an LLM call — keep this low when targeting
        /// metered cloud endpoints.
        #[arg(long, requires = "search")]
        limit: Option<u32>,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
    /// Generate a draft reply for a thread, grounded on the thread
    /// context plus the user's instruction. Output goes to stdout — pipe
    /// it into `$EDITOR` or your scratch buffer. Never auto-sends.
    /// Two equivalent forms:
    ///
    ///   - `mxr draft-assist THREAD_ID "decline politely"` (legacy positional)
    ///   - `mxr draft-assist --search 'from:acme' --first --instruct "..."` (search)
    ///
    /// The instruction can be a positional second argument OR provided
    /// via `--instruct` — pick whichever composes better. `--search`
    /// requires `--instruct`.
    DraftAssist {
        /// Thread ID to reply to.
        thread_id: Option<String>,
        /// Plain-language instruction (e.g. `"decline politely"`).
        /// Required unless `--instruct` is provided.
        instruction: Option<String>,
        /// Resolve target thread by query instead of a positional ID.
        #[arg(long, conflicts_with = "thread_id")]
        search: Option<String>,
        #[arg(long)]
        account: Option<String>,
        /// Use only the most recent matching thread.
        #[arg(long, requires = "search", conflicts_with = "limit")]
        first: bool,
        /// Cap the number of threads drafted for when --search is used.
        #[arg(long, requires = "search")]
        limit: Option<u32>,
        /// Long form of the positional instruction. Required when
        /// `--search` is used (no positional fallback).
        #[arg(long = "instruct", value_name = "TEXT")]
        instruct: Option<String>,
        /// Override the inferred tone (otherwise matched to how you write to
        /// this person).
        #[arg(long, value_enum)]
        register: Option<VoiceRegisterArg>,
        /// Override the inferred length.
        #[arg(long, value_enum)]
        length: Option<DraftLengthArg>,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
    /// Draft a new email or refine an existing local draft with LLM assistance.
    Draft {
        #[command(subcommand)]
        action: Option<DraftAction>,
        /// Recipient email for a new draft.
        #[arg(long, requires = "purpose")]
        to: Option<String>,
        /// Plain-language purpose for a new draft.
        #[arg(long, requires = "to")]
        purpose: Option<String>,
        /// Account key, email, or id.
        #[arg(long)]
        account: Option<String>,
        /// Register to use when recipient has no relationship profile.
        #[arg(long, value_enum)]
        register: Option<VoiceRegisterArg>,
        /// Desired length.
        #[arg(long, value_enum)]
        length: Option<DraftLengthArg>,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
    /// Measure how well mxr sorts mail: today's classifier against labelled
    /// scenarios.
    Classify {
        #[command(subcommand)]
        action: ClassifyAction,
        /// Limit to one account; the default covers every account.
        #[arg(long, global = true)]
        account: Option<String>,
        #[arg(long, global = true)]
        format: Option<OutputFormat>,
    },
    /// First-run setup wizard for demo, Gmail, or IMAP/SMTP.
    Setup {
        /// Legacy helper that drops a fake-provider account into the current
        /// config. Prefer `mxr demo` for an isolated two-account demo profile.
        #[arg(long)]
        demo: bool,
        /// Account key to use when writing the demo entry. Defaults to
        /// `demo`. Used to namespace the entry — handy if you want to
        /// keep a real account configured alongside.
        #[arg(long, default_value = "demo")]
        key: String,
        /// Skip the safety check that refuses to overwrite an existing
        /// account with the same key.
        #[arg(long)]
        force: bool,
    },
    /// Launch an isolated, realistic demo inbox without touching your real config.
    ///
    /// Once started, demo mode is sticky: every subsequent `mxr` command
    /// (search, cat, archive, web, etc.) operates on the demo profile until
    /// you run `mxr demo stop`.
    Demo {
        /// Optional subcommand. Defaults to starting the demo when omitted.
        #[command(subcommand)]
        action: Option<DemoAction>,
        /// Reset the demo profile before launching. Equivalent to `mxr demo reset`
        /// followed by `mxr demo`, kept as a flag for backward compatibility.
        #[arg(long)]
        reset: bool,
        /// Number of synthetic demo messages to seed. Defaults to a large mailbox
        /// so search, analytics, and video demos feel real.
        #[arg(long, default_value_t = 50_000)]
        messages: usize,
        /// Seed and sync the demo profile, but do not open the TUI.
        #[arg(long)]
        no_tui: bool,
    },
    /// Triage unknown senders: classify them as allow / deny / feed /
    /// paper-trail. Local-only consent metadata; never roundtrips to
    /// the provider.
    Screener {
        #[command(subcommand)]
        action: Option<ScreenerAction>,
        /// Restrict to a specific account.
        #[arg(long)]
        account: Option<String>,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
    /// Show per-sender relationship aggregates: volume, response cadence,
    /// open threads. The unfair advantage of having local SQLite — every
    /// other email tool reasons over messages, not people.
    #[command(subcommand_negates_reqs = true, args_conflicts_with_subcommands = true)]
    Sender {
        #[command(subcommand)]
        action: Option<SenderAction>,
        /// Email address (must match an existing contact).
        #[arg(required = true)]
        email: Option<String>,
        /// Restrict to a specific account; defaults to the only-or-default
        /// account if exactly one is configured.
        #[arg(long)]
        account: Option<String>,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
    /// Show or rebuild the inspectable relationship profile for a contact.
    Profile {
        email: String,
        #[arg(long)]
        account: Option<String>,
        #[arg(long)]
        rebuild: bool,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
    /// Rebuild relationship profiles for many contacts at once.
    Relationships {
        #[command(subcommand)]
        action: RelationshipsAction,
    },
    /// Find people who have answered similar questions before.
    /// Either give the message id of the question OR a free-text
    /// query; the daemon ranks answerers (not askers).
    Expert {
        /// Message id of the question. Mutually exclusive with --query.
        message_id: Option<String>,
        #[arg(long, conflicts_with = "message_id")]
        query: Option<String>,
        /// Include the current user in results (excluded by default).
        #[arg(long)]
        include_self: bool,
        #[arg(long)]
        account: Option<String>,
        #[arg(long, default_value_t = 5)]
        limit: u32,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
    /// Suggest "maybe include" Cc recipients for a draft. Excludes
    /// addresses already on the draft and never reveals Bcc'd
    /// addresses from prior threads.
    SuggestRecipients {
        /// Stored draft id. Mutually exclusive with --subject.
        #[arg(long, conflicts_with = "subject")]
        draft: Option<String>,
        /// Subject for an ephemeral draft. Pair with --body-stdin
        /// for the body.
        #[arg(long)]
        subject: Option<String>,
        /// Read the body from stdin.
        #[arg(long = "body-stdin")]
        body_stdin: bool,
        #[arg(long)]
        account: Option<String>,
        #[arg(long, default_value_t = 5)]
        limit: u32,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
    /// Explain an entity (email or term) using local evidence.
    Whois {
        query: String,
        #[arg(long)]
        account: Option<String>,
        #[arg(long, default_value_t = 10)]
        limit: u32,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
    /// Render a thread or recipient briefing, or a conversation's context.
    Briefing {
        #[command(subcommand)]
        action: BriefingAction,
    },
    /// Manage the cadence watchlist.
    Cadence {
        #[command(subcommand)]
        action: CadenceAction,
    },
    /// Show the recipient's typical reply-time bucket.
    ///
    /// When `--at` is given, also reports the expected reply time
    /// for that slot so you can compare a proposed send time
    /// against the recipient's fastest bucket. Same time forms as
    /// `mxr remind --when`: `tomorrow 9am`, `fri 19:00`, `in 2h`,
    /// or RFC3339.
    SendTime {
        #[arg(required = true)]
        recipients: Vec<String>,
        #[arg(long)]
        account: Option<String>,
        /// Proposed send time to evaluate against the recipient's
        /// historical buckets.
        #[arg(long)]
        at: Option<String>,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
    /// Preview how a time phrase resolves before using it.
    ///
    /// Every flag that takes a time (`snooze --until`, `send --at`,
    /// `send --remind-after`, `remind --when`, `send-time --at`) reads the
    /// same phrases, in local time with your snooze hours: `tomorrow`,
    /// `tonight`, `weekend`, `fri`, `fri 3`, `tue 9am`, `next week`,
    /// `next month`, `3 oct 5pm`, `in 2h`, `3d`, `eod`, `noon`, RFC3339.
    /// Ambiguous phrases list every reading; the first is what a flag uses.
    Time {
        /// The phrase to resolve, such as "fri 3" or "in 2d".
        #[arg(required = true, num_args = 1..)]
        phrase: Vec<String>,
        /// Resolve relative to this RFC3339 instant instead of now.
        #[arg(long, value_name = "RFC3339")]
        now: Option<chrono::DateTime<chrono::Utc>>,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
    /// List or rebuild the citation-backed decision log.
    Decisions {
        #[command(subcommand)]
        action: Option<DecisionsAction>,
        #[arg(long)]
        account: Option<String>,
        #[arg(long)]
        topic: Option<String>,
        #[arg(long = "since")]
        since_days: Option<u32>,
        #[arg(long, default_value_t = 50)]
        limit: u32,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
    /// Ask a question against the local archive. Returns a citation-
    /// validated answer; the daemon rejects LLM citations that point
    /// to messages outside the retrieved set.
    Ask {
        /// The question to ask.
        question: String,
        #[arg(long)]
        account: Option<String>,
        #[arg(long)]
        from: Option<String>,
        #[arg(long)]
        to: Option<String>,
        #[arg(long)]
        after: Option<String>,
        #[arg(long)]
        before: Option<String>,
        #[arg(long, value_enum, default_value_t = ArchiveAskModeArg::Hybrid)]
        mode: ArchiveAskModeArg,
        #[arg(long, default_value_t = 8)]
        limit: u32,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
    /// List the replies you owe: the desk's You owe lane (mail from
    /// people in your inbox, from someone you've written to), most
    /// overdue against your usual pace with them first.
    Owed {
        #[arg(long)]
        account: Option<String>,
        /// Only include threads waiting at least this many days.
        #[arg(long = "since")]
        older_than_days: Option<u32>,
        /// Only include threads whose latest inbound landed in the
        /// last N days (excludes ancient unanswered threads).
        #[arg(long = "within")]
        within_days: Option<u32>,
        #[arg(long, default_value_t = 50)]
        limit: u32,
        /// Every thread whose latest inbound message has no later reply
        /// from you, newsletters and archived mail included, ranked by
        /// the sender's usual cadence. The list before the desk filter.
        #[arg(long)]
        all: bool,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
    #[command(about = mxr_protocol::messages_copy::HEADER, long_about = MESSAGES_LONG_ABOUT)]
    Messages {
        #[command(subcommand)]
        action: Option<MessagesAction>,
        /// Limit to one account; the default covers every account.
        #[arg(long, global = true)]
        account: Option<String>,
        #[arg(long, global = true)]
        format: Option<OutputFormat>,
    },
    #[command(
        about = "The one-time code from your latest sign-in email, ready to paste",
        long_about = CODE_LONG_ABOUT
    )]
    Code {
        /// List recent codes, expired ones too, instead of only the latest.
        #[arg(long)]
        all: bool,
        /// Put the code on the clipboard as well (pbcopy, wl-copy or xclip).
        #[arg(long, conflicts_with = "all")]
        copy: bool,
        /// Limit to one account; the default covers every account.
        #[arg(long)]
        account: Option<String>,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
    #[command(about = mxr_protocol::now_copy::HEADER, long_about = NOW_LONG_ABOUT)]
    Now {
        /// Limit to one account; the default covers every account.
        #[arg(long)]
        account: Option<String>,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
    #[command(
        about = "Where every email that arrived went, counted once each",
        long_about = ARRIVALS_LONG_ABOUT
    )]
    Arrivals {
        #[command(subcommand)]
        action: Option<ArrivalsAction>,
        /// Limit to one account; the default covers every account.
        #[arg(long, global = true)]
        account: Option<String>,
        #[arg(long, global = true)]
        format: Option<OutputFormat>,
    },
    /// Move one email to a mode (X), or with --sender all of its sender's
    /// mail (P). Todos and Records add the email there. Undo with `mxr
    /// corrections undo <id>`.
    ///
    /// Named `reclassify`, not `move`: `move` already means moving a
    /// message to a label/folder.
    #[command(name = "reclassify")]
    Move {
        /// The email's message id.
        message_id: String,
        /// messages, todos, notices, newsletters or records.
        mode: String,
        /// Set the sender's mode for this and all their mail (Messages,
        /// Notices or Newsletters).
        #[arg(long)]
        sender: bool,
        /// Say what would move, and change nothing.
        #[arg(long)]
        dry_run: bool,
        /// Answer a "Not sure" question from Now; keeping the email where
        /// it is counts as an answer.
        #[arg(long)]
        not_sure: bool,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
    /// Every move, sender mode and Not-sure answer, newest first
    Corrections {
        #[command(subcommand)]
        action: Option<CorrectionsAction>,
        /// Limit to one account; the default covers every account.
        #[arg(long, global = true)]
        account: Option<String>,
        #[arg(long, global = true, default_value_t = 50)]
        limit: u32,
        #[arg(long, global = true)]
        format: Option<OutputFormat>,
    },
    /// What needs you, not what arrived: replies you owe, promises
    /// coming due, threads waiting on someone, and new mail from people,
    /// each with the reason it is there. Everything else is summarised
    /// as counts.
    Desk {
        #[command(subcommand)]
        action: Option<DeskAction>,
        /// Limit to one account; the default covers every account.
        #[arg(long)]
        account: Option<String>,
        /// Rows to show per lane; each lane still reports its total.
        #[arg(long, default_value_t = 25)]
        limit: u32,
        /// Show what each conversation is about and what it asks of you,
        /// where a model has already written it. Never waits on a model;
        /// `mxr briefing gists --generate` queues the missing ones.
        #[arg(long)]
        gists: bool,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
    /// Newsletters you chose, as an edition. Read when you like.
    /// Newest since your last visit first, the sources you read most on
    /// top, and nothing owed: items fade unless you keep them on Later.
    #[command(name = "newsletters", visible_alias = "reading")]
    Reading {
        #[command(subcommand)]
        action: Option<ReadingAction>,
        /// Limit to one account; the default covers every account.
        #[arg(long, global = true)]
        account: Option<String>,
        #[arg(long, global = true)]
        format: Option<OutputFormat>,
    },
    /// Notices grouped by sender: receipts, notifications and other
    /// automated mail in your inbox, each with the reason it is here.
    PaperTrail {
        #[command(flatten)]
        args: PlaceArgs,
    },
    /// Archive everything unpinned in Newsletters or Notices, or in one
    /// sender's bundle there. Preview with --dry-run, then archive with
    /// --yes; `mxr undo` reverses it.
    Sweep {
        place: PlaceArg,
        /// Only this sender's bundle.
        #[arg(long)]
        sender: Option<String>,
        /// Limit to one account; the default covers every account.
        #[arg(long)]
        account: Option<String>,
        /// Show what would be archived without changing anything.
        #[arg(long, conflicts_with = "yes")]
        dry_run: bool,
        /// Archive without asking.
        #[arg(long)]
        yes: bool,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
    /// Pin messages so a sweep leaves them where they are. Pins are local
    /// to this machine.
    Pin {
        #[arg(value_name = "MESSAGE_ID", required = true)]
        message_ids: Vec<String>,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
    /// Unpin messages: the next sweep takes them too.
    Unpin {
        #[arg(value_name = "MESSAGE_ID", required = true)]
        message_ids: Vec<String>,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
    /// Why a message is where it is: people, Newsletters, Notices or
    /// screened out, and the rule that decided it.
    Why {
        message_id: String,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
    /// List, find, keep or resolve commitments: promises made in mail.
    Commitments {
        #[command(subcommand)]
        action: Option<CommitmentsAction>,
        #[arg(long = "contact")]
        contact: Option<String>,
        #[arg(long)]
        status: Option<CommitmentStatusArg>,
        #[arg(long)]
        account: Option<String>,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
    /// Show or rebuild the account-level user voice profile.
    Voice {
        #[command(subcommand)]
        action: Option<VoiceAction>,
        #[arg(long)]
        account: Option<String>,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
    /// Score or rewrite text using the deterministic humanizer gate.
    Humanize {
        #[command(subcommand)]
        action: HumanizeAction,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
    /// Manage compose snippets (`;name` expansions)
    Snippets {
        #[command(subcommand)]
        action: Option<SnippetsAction>,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
    #[command(
        name = "todos",
        visible_alias = "todo",
        about = mxr_protocol::todo_copy::HEADER,
        long_about = TODO_LONG_ABOUT
    )]
    Todo {
        #[command(subcommand)]
        action: Option<TodoAction>,
        /// Limit to one account; the default covers every account.
        #[arg(long, global = true)]
        account: Option<String>,
        #[arg(long, global = true)]
        format: Option<OutputFormat>,
    },
    #[command(
        about = mxr_protocol::archive_copy::HEADER,
        long_about = RECORDS_LONG_ABOUT
    )]
    Records {
        #[command(subcommand)]
        action: Option<RecordsAction>,
        /// Limit to one account; the default covers every account.
        #[arg(long, global = true)]
        account: Option<String>,
        #[arg(long, global = true)]
        format: Option<OutputFormat>,
    },
    #[command(
        name = "notices",
        visible_alias = "updates",
        about = mxr_protocol::updates_copy::HEADER,
        long_about = UPDATES_LONG_ABOUT
    )]
    Updates {
        #[command(subcommand)]
        action: Option<UpdatesAction>,
        /// A past cut, as its time ("08:00") or RFC3339; the latest cut when
        /// omitted.
        #[arg(long, global = true)]
        cut: Option<String>,
        /// List every update past its relevancy window (one-time codes,
        /// sign-in alerts, offers) instead of hiding them.
        #[arg(long)]
        expired: bool,
        /// Limit to one account; the default covers every account.
        #[arg(long, global = true)]
        account: Option<String>,
        #[arg(long, global = true)]
        format: Option<OutputFormat>,
    },
    /// Every keyboard shortcut in the TUI and the web app, from one definition
    Keys {
        #[command(subcommand)]
        action: Option<KeysAction>,
        /// Only this client's keys.
        #[arg(long, global = true)]
        client: Option<KeyClientArg>,
        /// Only keys live in this place: a TUI context or web scope, such as todos.
        #[arg(long, global = true)]
        context: Option<String>,
        #[arg(long, global = true)]
        format: Option<OutputFormat>,
    },
    /// How each mode explains itself: its job, empty states, keys and hints
    Modes {
        #[command(subcommand)]
        action: ModesAction,
        #[arg(long, global = true)]
        format: Option<OutputFormat>,
    },
    /// Track packages and deliveries detected in your mail
    Deliveries {
        #[command(subcommand)]
        action: Option<DeliveriesAction>,
        #[arg(long)]
        account: Option<String>,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
    /// Manage outgoing compose signatures
    Signatures {
        #[command(subcommand)]
        action: Option<SignaturesAction>,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
    /// Set or cancel a follow-up reminder on an outbound message.
    /// Reminders fire if no reply has arrived by the given time —
    /// surfacing the message back to the user as a follow-up.
    Remind {
        message_id: String,
        #[arg(long)]
        account: Option<String>,
        /// When to fire the reminder. Same forms accepted by `mxr snooze --until`:
        /// `in 2h`, `in 5d`, `tomorrow 9am`, `monday 17:00`, RFC3339.
        #[arg(long, conflicts_with = "cancel")]
        when: Option<String>,
        /// Cancel an existing reminder on this message.
        #[arg(long)]
        cancel: bool,
    },
    /// Manage semantic search profiles and indexing
    Semantic {
        #[command(subcommand)]
        action: Option<SemanticAction>,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
    /// Talk to the assistant about your mail. It reads, searches and saves
    /// new drafts freely; every other change waits for your approval.
    Assistant {
        #[command(subcommand)]
        action: AssistantAction,
        #[arg(long, global = true)]
        format: Option<OutputFormat>,
    },
    /// Inspect local/cloud LLM provider status
    Llm {
        #[command(subcommand)]
        action: Option<LlmAction>,
        #[arg(long, global = true)]
        format: Option<OutputFormat>,
    },
    /// Manage local notification chimes
    Chimes {
        #[command(subcommand)]
        action: Option<ChimesAction>,
        #[arg(long, global = true)]
        format: Option<OutputFormat>,
    },
    /// List senders with unsubscribe support
    #[command(alias = "unsub")]
    Subscriptions {
        #[arg(long, default_value = "200")]
        limit: u32,
        #[arg(long)]
        account: Option<String>,
        /// Rank by newsletter ROI: lowest open-rate first, ties broken by
        /// archived-unread descending. Highlights the lists most worth dropping.
        #[arg(long)]
        rank: bool,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
    /// List top inbound senders by message volume.
    ///
    /// `--since` restricts the count window to recent messages so the
    /// ranking reflects *current* noise, not all-time history. Accepts
    /// shorthand durations like `7d` / `4w` / `12h`, or an RFC-3339
    /// timestamp (`2026-02-01T00:00:00Z`).
    Senders {
        #[arg(long, default_value = "20")]
        top: u32,
        #[arg(long)]
        account: Option<String>,
        /// Only count messages received within this window. Defaults
        /// to unbounded (all-time).
        #[arg(long)]
        since: Option<String>,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
    /// Roll up disk consumption by sender, mimetype, or label.
    Storage {
        /// Group by which dimension. One of: sender, mimetype, label.
        #[arg(long, value_enum, default_value_t = StorageGroupByArg::Sender)]
        by: StorageGroupByArg,
        /// Maximum buckets to return.
        #[arg(long, default_value = "50")]
        limit: u32,
        /// Restrict to a single account by id.
        #[arg(long)]
        account: Option<String>,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
    /// Surface relationship analytics from the materialized contacts table.
    Contacts {
        #[command(subcommand)]
        action: ContactsAction,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
    /// Year-in-review summary: volume, time patterns, top contacts,
    /// reply discipline, storage, newsletters, superlatives. Like Spotify
    /// Wrapped but for your inbox.
    Wrapped {
        /// Year-to-date (default if no window flag given): Jan 1 → now.
        #[arg(long, conflicts_with_all = ["year", "since_days"])]
        ytd: bool,
        /// Specific calendar year (Jan 1 → Dec 31 UTC).
        #[arg(long, conflicts_with_all = ["ytd", "since_days"])]
        year: Option<i32>,
        /// Last N days. Useful for quarterly or ad-hoc reviews.
        #[arg(long, conflicts_with_all = ["ytd", "year"])]
        since_days: Option<u32>,
        #[arg(long)]
        account: Option<String>,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
    /// Reply-latency percentiles (clock + business-hours) per direction.
    ResponseTime {
        /// Measure their reply time to my outbound (`they_replied`). Default
        /// is mine: how long I take to reply to inbound messages.
        #[arg(long)]
        theirs: bool,
        /// Restrict to a single counterparty by email.
        #[arg(long)]
        counterparty: Option<String>,
        /// Restrict to reply pairs from the last N days.
        #[arg(long)]
        since_days: Option<u32>,
        #[arg(long)]
        account: Option<String>,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
    /// List stale threads waiting for a reply (mine = my turn, theirs = theirs).
    Stale {
        /// Latest message in thread is inbound (I owe a reply). Default if neither flag set.
        #[arg(long, conflicts_with = "theirs")]
        mine: bool,
        /// Latest message in thread is outbound (they owe a reply).
        #[arg(long, conflicts_with = "mine")]
        theirs: bool,
        /// Threshold in days; threads with more recent activity are excluded.
        #[arg(long, default_value = "14")]
        older_than_days: u32,
        /// Upper bound: threads idle for longer than this are also excluded
        /// (default ~1 year). Keeps the result actionable instead of
        /// surfacing decade-old archives. Set high to widen the window.
        #[arg(long, default_value = "365")]
        within_days: u32,
        #[arg(long, default_value = "100")]
        limit: u32,
        #[arg(long)]
        account: Option<String>,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
    /// Trigger or query sync. Triggering starts a sync in the daemon and returns as soon as it has started; the account keeps syncing afterwards, through the rest of a backfill and any queued tick. Use --wait to wait for the account itself to go idle.
    Sync {
        #[arg(long)]
        account: Option<String>,
        /// Start or join sync for every enabled sync-capable account.
        #[arg(long, conflicts_with = "account")]
        all: bool,
        /// Show the exact accounts selected for --all without starting sync.
        #[arg(long, requires = "all", conflicts_with_all = ["status", "wait"])]
        dry_run: bool,
        #[arg(long)]
        status: bool,
        /// Keep waiting until the account itself reports idle, then print its status in JSON mode.
        #[arg(long)]
        wait: bool,
        /// Maximum seconds --wait spends waiting for the account to go idle; does not bound the sync itself. Default 60.
        #[arg(long, default_value_t = 60)]
        wait_timeout_secs: u64,
        /// Output format. JSON prints the trigger's acknowledgement, and with
        /// --wait the account's final status.
        #[arg(long, value_enum)]
        format: Option<OutputFormat>,
    },
    /// Show daemon status
    Status {
        #[arg(long)]
        format: Option<OutputFormat>,
        #[arg(long)]
        watch: bool,
        /// Show how fresh the local mail is instead: when the newest message
        /// arrived, each account's sync health, and the last arrivals with
        /// the modes they went to.
        #[arg(long, conflicts_with = "watch")]
        freshness: bool,
        /// With --freshness: one account (name, email or id). Default: every
        /// account, showing the freshest mail and the worst sync state.
        #[arg(long, requires = "freshness")]
        account: Option<String>,
        /// With --freshness: how many arrivals to list (default 5, at most 50).
        #[arg(long, requires = "freshness")]
        limit: Option<u32>,
    },
    /// Start or reopen the local HTTP/WebSocket bridge and open the web app in
    /// the default browser. Runs detached by default; use `mxr web stop` to
    /// stop the detached bridge.
    Web {
        #[command(subcommand)]
        action: Option<WebAction>,
        /// Bind address for the bridge. Defaults to loopback.
        #[arg(long, default_value = "127.0.0.1")]
        host: String,
        /// Bridge port. Defaults to a fixed local URL port. `0` picks an
        /// ephemeral port (useful for tests).
        #[arg(long, default_value_t = 42829)]
        port: u16,
        /// Print the launch URL instead of opening the browser.
        #[arg(long)]
        print_url: bool,
        /// Emit a private desktop launch packet on stdout; never put the code in a URL.
        #[arg(long, hide = true, conflicts_with = "foreground")]
        session_json: bool,
        /// Do not open the system browser; just print the URL.
        #[arg(long)]
        no_open: bool,
        /// Try the next available port if `--port` is in use.
        #[arg(long)]
        auto_port: bool,
        /// Fail immediately if `--port` is in use. This is the default;
        /// kept as an explicit compatibility flag.
        #[arg(long)]
        strict_port: bool,
        #[arg(long, hide = true, value_name = "HOST")]
        remote_host: Option<String>,
        /// Run the bridge in the foreground instead of detaching it.
        #[arg(long)]
        foreground: bool,
        /// Internal marker for the detached child process.
        #[arg(long, hide = true)]
        detached_child: bool,
    },
    /// Watch daemon events
    Events {
        #[arg(long = "type")]
        event_type: Option<String>,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
    /// Browse the local user-activity log (the git-reflog for your inbox).
    /// Strictly local: never transmitted off-device. See `mxr activity --help`.
    #[command(alias = "act")]
    Activity {
        #[command(subcommand)]
        action: ActivityAction,
    },
    /// Show persisted event history
    History {
        /// Exact category match (e.g. `mutation`, `sync`).
        #[arg(long)]
        category: Option<String>,
        /// Category prefix (e.g. `sync.`). Matches `category LIKE prefix%`.
        #[arg(long)]
        category_prefix: Option<String>,
        #[arg(long)]
        level: Option<String>,
        /// Free-text substring match against `summary` and `details`. Case-insensitive.
        #[arg(long)]
        search: Option<String>,
        /// Lower-bound timestamp. Accepts `1h`/`3d`/`2w` or ISO date.
        #[arg(long)]
        since: Option<String>,
        /// Upper-bound timestamp. Accepts `1h`/`3d`/`2w` or ISO date.
        #[arg(long)]
        until: Option<String>,
        /// Result offset for paging.
        #[arg(long, default_value_t = 0)]
        offset: u32,
        #[arg(long, default_value = "50")]
        limit: u32,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
    /// Unread summary for status bars
    Notify {
        #[arg(long)]
        format: Option<OutputFormat>,
        #[arg(long)]
        watch: bool,
    },
    /// View daemon logs
    Logs {
        #[arg(long)]
        no_follow: bool,
        #[arg(long)]
        level: Option<String>,
        #[arg(long)]
        since: Option<String>,
        /// Free-text substring filter applied to each log line. Case-insensitive.
        #[arg(long)]
        search: Option<String>,
        /// Initial matching tail across retained logs (1..=10000). Default 200.
        #[arg(long, default_value_t = 200, value_parser = clap::value_parser!(u32).range(1..=10000))]
        limit: u32,
        #[arg(long)]
        purge: bool,
        /// Preview the same owned-archive/event cutoff without deleting anything.
        #[arg(long, requires = "purge")]
        dry_run: bool,
        /// Output format. `json`/`jsonl` emit one JSON object per line with
        /// `{ timestamp, level, message, raw }` fields parsed from JSON or legacy text.
        #[arg(long, value_enum)]
        format: Option<OutputFormat>,
    },
    /// Destroy local mxr runtime state after stopping the daemon. Preserves config.toml and credentials by default. Use --including-config to also delete config.toml. Destructive; use --dry-run to preview.
    Reset {
        /// Required explicit scope marker for destructive execution
        #[arg(long, required = true)]
        hard: bool,
        /// Show the exact reset plan without deleting anything
        #[arg(long)]
        dry_run: bool,
        /// Also delete config.toml. Credentials/keychain remain preserved.
        #[arg(long)]
        including_config: bool,
        /// Required for non-interactive destructive execution only
        #[arg(long = "yes-i-understand-this-destroys-local-state")]
        yes_i_understand_this_destroys_local_state: bool,
    },
    /// Inspect or reconcile a restored profile without replaying old work.
    Recovery {
        #[command(subcommand)]
        action: RecoveryAction,
    },
    /// Create, inspect or restore an offline profile backup.
    Backup {
        #[command(subcommand)]
        action: BackupAction,
    },
    /// Destroy local mxr runtime state after stopping the daemon. Alias for `mxr reset --hard`. Preserves config.toml and credentials by default. Use --including-config to also delete config.toml. Destructive; use --dry-run to preview.
    Burn {
        /// Show the exact reset plan without deleting anything
        #[arg(long)]
        dry_run: bool,
        /// Also delete config.toml. Credentials/keychain remain preserved.
        #[arg(long)]
        including_config: bool,
        /// Required for non-interactive destructive execution only
        #[arg(long = "yes-i-understand-this-destroys-local-state")]
        yes_i_understand_this_destroys_local_state: bool,
    },
    /// Generate a sanitized diagnostic bundle
    BugReport {
        #[arg(long)]
        edit: bool,
        #[arg(long)]
        stdout: bool,
        #[arg(long)]
        clipboard: bool,
        #[arg(long)]
        github: bool,
        #[arg(long)]
        output: Option<PathBuf>,
        #[arg(long)]
        verbose: bool,
        #[arg(long)]
        full_logs: bool,
        #[arg(long)]
        no_sanitize: bool,
        #[arg(long)]
        since: Option<String>,
    },
    /// Manage accounts
    Accounts {
        #[command(subcommand)]
        action: Option<AccountsAction>,
        /// Output format for `accounts` (the no-subcommand listing).
        #[arg(long, value_enum, global = true)]
        format: Option<OutputFormat>,
    },
    /// See and install the other mxr apps for the computer that runs mxr
    Apps {
        #[command(subcommand)]
        action: Option<AppsAction>,
        #[arg(long, value_enum, global = true)]
        format: Option<OutputFormat>,
    },
    /// Run diagnostics
    Doctor {
        #[arg(long)]
        reindex: bool,
        #[arg(long)]
        reindex_semantic: bool,
        /// Backfill semantic chunks/embeddings for existing messages.
        #[arg(long)]
        backfill_semantic: bool,
        #[arg(long)]
        check: bool,
        #[arg(long)]
        semantic_status: bool,
        #[arg(long)]
        verbose: bool,
        #[arg(long)]
        index_stats: bool,
        #[arg(long)]
        store_stats: bool,
        /// Reclassify Unknown directions, backfill list_ids, resolve reply
        /// pair pending, refresh contacts, fill business-hours latency. Idempotent.
        #[arg(long)]
        rebuild_analytics: bool,
        /// Force a full refresh of the materialized contacts table.
        #[arg(long)]
        refresh_contacts: bool,
        /// Recompute the `link_count` + `body_word_count` for every message so
        /// the tri-state link indicator and `has:link*` filters populate on
        /// rows synced before the link-extractor existed.
        #[arg(long)]
        recompute_link_counts: bool,
        /// Rewrite the database file to hand free space back to the disk.
        /// Writes wait while it runs; preview first with --dry-run.
        #[arg(long)]
        compact: bool,
        /// With --compact, report what it would reclaim and change nothing.
        #[arg(long, requires = "compact")]
        dry_run: bool,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
    /// Manage labels
    Labels {
        #[command(subcommand)]
        action: Option<LabelsAction>,
        #[arg(long)]
        account: Option<String>,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
    /// Manage personal categories independently of provider labels
    Categories {
        #[command(subcommand)]
        action: Option<CategoriesAction>,
        #[arg(long)]
        account: Option<String>,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
    /// Manage rules
    Rules {
        #[command(subcommand)]
        action: Option<RulesAction>,
        #[arg(long)]
        format: Option<OutputFormat>,
    },

    /// Compose a new email
    #[command(group = clap::ArgGroup::new("html_body").args(["html_file", "html_stdin"]))]
    Compose {
        /// Recipient(s), comma-separated
        #[arg(long)]
        to: Option<String>,
        /// CC recipient(s)
        #[arg(long)]
        cc: Option<String>,
        /// BCC recipient(s)
        #[arg(long)]
        bcc: Option<String>,
        /// Subject line
        #[arg(long)]
        subject: Option<String>,
        /// Message body as string
        #[arg(long, conflicts_with = "body_stdin")]
        body: Option<String>,
        /// Read message body from stdin
        #[arg(long, conflicts_with = "body")]
        body_stdin: bool,
        /// Send this HTML file as the message body, preserved exactly.
        /// mxr does not reformat, wrap, minify, or sanitise it — tables,
        /// inline CSS, `<style>` blocks, media queries and Outlook
        /// conditional comments all survive. Dangerous active content
        /// (scripts, forms, `javascript:` URLs) is reported and refused
        /// rather than stripped. Mutually exclusive with the markdown
        /// body flags.
        #[arg(long, value_name = "PATH", conflicts_with_all = ["body", "body_stdin", "html_stdin"])]
        html_file: Option<PathBuf>,
        /// Read the HTML body from stdin. Same rules as `--html-file`.
        #[arg(long, conflicts_with_all = ["body", "body_stdin", "html_file"])]
        html_stdin: bool,
        /// Plain-text alternative for an HTML body. Without it mxr
        /// generates one from the HTML deterministically; the HTML is
        /// never altered either way.
        #[arg(long, value_name = "PATH", requires = "html_body")]
        text_file: Option<PathBuf>,
        /// Attach an image as a CID-referenced inline asset, as
        /// `--inline NAME=PATH`, so the HTML can use `<img src="cid:NAME">`.
        /// Repeatable. Requires an HTML body.
        #[arg(long, value_name = "CID=PATH", action = clap::ArgAction::Append, requires = "html_body")]
        inline: Vec<String>,
        /// Append this HTML file to an HTML body before `</body>`.
        /// Signatures are never injected into supplied HTML automatically —
        /// pass this to opt in. Markdown composition is unaffected.
        #[arg(
            long,
            value_name = "PATH",
            requires = "html_body",
            conflicts_with = "no_signature"
        )]
        signature_html: Option<PathBuf>,
        /// File path to attach (repeatable)
        #[arg(long, action = clap::ArgAction::Append)]
        attach: Vec<PathBuf>,
        /// Account to send from, or an owned address to send as. Accepts an
        /// account name/key, the account's primary email, or any registered
        /// alias (`mxr accounts addresses`); an alias sets both the account
        /// and the From address. When one alias is registered on several
        /// accounts, disambiguate with `--account`.
        #[arg(long)]
        from: Option<String>,
        /// Disambiguate which account to send from when `--from` names an
        /// address registered on more than one account.
        #[arg(long)]
        account: Option<String>,
        /// Insert this signature by name instead of the scoped default.
        /// Markdown bodies only: a named signature is never spliced into a
        /// supplied HTML document, so pairing this with `--html-file` /
        /// `--html-stdin` would accept the flag and do nothing. Append a
        /// signature to an HTML body with `--signature-html` instead.
        #[arg(long, conflicts_with_all = ["no_signature", "html_body"])]
        signature: Option<String>,
        /// Do not insert any signature. Stays legal alongside an HTML body:
        /// it asks for the behaviour an HTML compose already has, so honouring
        /// it silently is honest. `--signature-html` is what it conflicts with.
        #[arg(long)]
        no_signature: bool,
        /// Skip confirmation prompt
        #[arg(long)]
        yes: bool,
        /// Save as a draft instead of sending. Never transmits; the
        /// message lands in `mxr drafts` and is sent later with
        /// `mxr send <draft-id> --expected-revision <reviewed-revision> --expected-workspace '<owner-json>'`. Mutually exclusive with `--yes`, so
        /// no added flag can turn a draft into a send.
        #[arg(long, conflicts_with = "yes")]
        draft: bool,
        /// Show what would be sent without sending
        #[arg(long)]
        dry_run: bool,
        #[arg(long)]
        format: Option<OutputFormat>,
        /// Build a transient draft from these args and run the
        /// pre-send safety pipeline against it without sending or
        /// saving. Exit non-zero only on Blocker issues. Useful for
        /// CI/pre-commit hooks: pipe a body in and assert the JSON
        /// report.
        #[arg(long, conflicts_with_all = ["dry_run", "yes", "draft"])]
        check: bool,
        /// With `--check`: skip LLM-backed checks (answer-coverage).
        /// Has no effect on a real send.
        #[arg(long, requires = "check")]
        no_llm: bool,
        #[command(subcommand)]
        action: Option<Box<ComposeAction>>,
    },
    /// Reply to a message
    Reply {
        /// Message ID to reply to
        message_id: String,
        #[arg(long)]
        account: Option<String>,
        /// Send from this owned address (the account primary or a registered
        /// alias). Defaults to the address the original was delivered to.
        #[arg(long)]
        from: Option<String>,
        /// Inline reply body (skip $EDITOR)
        #[arg(long)]
        body: Option<String>,
        /// Read reply body from stdin
        #[arg(long)]
        body_stdin: bool,
        /// File path to attach (repeatable)
        #[arg(long, action = clap::ArgAction::Append)]
        attach: Vec<PathBuf>,
        /// Insert this signature by name instead of the scoped default
        #[arg(long, conflicts_with = "no_signature")]
        signature: Option<String>,
        /// Do not insert any signature
        #[arg(long)]
        no_signature: bool,
        /// Skip confirmation
        #[arg(long)]
        yes: bool,
        /// Save as a draft instead of sending. Never transmits; the
        /// reply lands in `mxr drafts` (threaded, ready to send with
        /// `mxr send <draft-id> --expected-revision <reviewed-revision> --expected-workspace '<owner-json>'`). Mutually exclusive with `--yes`, so
        /// no added flag can turn a draft into a send.
        #[arg(long, conflicts_with = "yes")]
        draft: bool,
        /// Show what would be sent
        #[arg(long)]
        dry_run: bool,
        /// After sending, remind if no reply has arrived by this time.
        /// Same forms as `mxr remind --when`: `in 2h`, `tomorrow 9am`,
        /// `monday 17:00`, RFC3339.
        #[arg(
            long,
            value_name = "TIME",
            requires = "yes",
            conflicts_with = "dry_run"
        )]
        remind_after: Option<String>,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
    /// Reply to all recipients
    ReplyAll {
        /// Message ID to reply to
        message_id: String,
        #[arg(long)]
        account: Option<String>,
        /// Send from this owned address (the account primary or a registered
        /// alias). Defaults to the address the original was delivered to.
        #[arg(long)]
        from: Option<String>,
        /// Inline reply body
        #[arg(long)]
        body: Option<String>,
        /// Read body from stdin
        #[arg(long)]
        body_stdin: bool,
        /// File path to attach (repeatable)
        #[arg(long, action = clap::ArgAction::Append)]
        attach: Vec<PathBuf>,
        /// Insert this signature by name instead of the scoped default
        #[arg(long, conflicts_with = "no_signature")]
        signature: Option<String>,
        /// Do not insert any signature
        #[arg(long)]
        no_signature: bool,
        /// Skip confirmation
        #[arg(long)]
        yes: bool,
        /// Save as a draft instead of sending. Never transmits; the
        /// reply lands in `mxr drafts` (threaded, ready to send with
        /// `mxr send <draft-id> --expected-revision <reviewed-revision> --expected-workspace '<owner-json>'`). Mutually exclusive with `--yes`, so
        /// no added flag can turn a draft into a send.
        #[arg(long, conflicts_with = "yes")]
        draft: bool,
        /// Show what would be sent
        #[arg(long)]
        dry_run: bool,
        /// After sending, remind if no reply has arrived by this time.
        /// Same forms as `mxr remind --when`: `in 2h`, `tomorrow 9am`,
        /// `monday 17:00`, RFC3339.
        #[arg(
            long,
            value_name = "TIME",
            requires = "yes",
            conflicts_with = "dry_run"
        )]
        remind_after: Option<String>,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
    /// Forward a message
    Forward {
        /// Message ID to forward
        message_id: String,
        #[arg(long)]
        account: Option<String>,
        /// Send from this owned address (the account primary or a registered
        /// alias). Defaults to the address the original was delivered to.
        #[arg(long)]
        from: Option<String>,
        /// Forward to recipient(s)
        #[arg(long)]
        to: Option<String>,
        /// Inline body
        #[arg(long)]
        body: Option<String>,
        /// Read body from stdin
        #[arg(long)]
        body_stdin: bool,
        /// File path to attach (repeatable)
        #[arg(long, action = clap::ArgAction::Append)]
        attach: Vec<PathBuf>,
        /// Insert this signature by name instead of the scoped default
        #[arg(long, conflicts_with = "no_signature")]
        signature: Option<String>,
        /// Do not insert any signature
        #[arg(long)]
        no_signature: bool,
        /// Skip confirmation
        #[arg(long)]
        yes: bool,
        /// Save as a draft instead of sending. Never transmits; the
        /// forward lands in `mxr drafts`, ready to send with
        /// `mxr send <draft-id> --expected-revision <reviewed-revision> --expected-workspace '<owner-json>'`. Mutually exclusive with `--yes`, so
        /// no added flag can turn a draft into a send.
        #[arg(long, conflicts_with = "yes")]
        draft: bool,
        /// Show what would be sent
        #[arg(long)]
        dry_run: bool,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
    /// Manage drafts: list (default), show scheduled sends, recover orphaned
    /// in-flight sends, check outcomes, edit, delete, or sync drafts
    /// with a provider.
    Drafts {
        #[command(subcommand)]
        action: Option<DraftsAction>,
        #[arg(long, global = true)]
        account: Option<String>,
        #[arg(long, global = true)]
        format: Option<OutputFormat>,
    },
    /// Inspect a send operation after disconnect, including after draft cleanup.
    SendOutcome {
        /// Preview or resume a legacy false-unknown using matched daemon log evidence.
        #[arg(long)]
        recover_known_not_submitted: bool,
        #[arg(long, requires = "recover_known_not_submitted")]
        dry_run: bool,
        /// Evidence fingerprint returned by the recovery preview.
        #[arg(long, requires = "recover_known_not_submitted")]
        expected_evidence_sha256: Option<String>,
        /// Original workspace JSON retained with the send review.
        #[arg(long)]
        expected_workspace: Option<String>,
        operation_id: String,
        #[arg(long)]
        account: String,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
    /// Send a draft by ID
    Send {
        /// Workspace JSON returned by the reviewed preview; required for sending.
        #[arg(long)]
        expected_workspace: Option<String>,
        /// Revision returned by the reviewed preview. Required for sending now.
        #[arg(long)]
        expected_revision: Option<i64>,
        /// Stable identity retained before submission; defaults to draft ID/revision.
        #[arg(long)]
        operation_id: Option<String>,
        /// Draft ID to send
        draft_id: String,
        #[arg(long)]
        account: Option<String>,
        /// Show what would be sent (sender, recipients, subject, byte count) without sending
        #[arg(long)]
        dry_run: bool,
        #[arg(long)]
        format: Option<OutputFormat>,
        /// Schedule the draft to be sent later instead of sending now.
        /// Same forms as `mxr snooze --until`: `in 2h`, `tomorrow 9am`,
        /// `monday 17:00`, RFC3339. Use `mxr unsend <draft-id>` to cancel.
        #[arg(long, value_name = "TIME", conflicts_with = "dry_run")]
        at: Option<String>,
        /// After sending now, remind if no reply has arrived by this time.
        /// Same forms as `mxr remind --when`: `in 2h`, `tomorrow 9am`,
        /// `monday 17:00`, RFC3339.
        #[arg(long, value_name = "TIME", conflicts_with_all = ["dry_run", "at", "check"])]
        remind_after: Option<String>,
        /// Run the safety pipeline against the draft and exit without
        /// sending. Exit non-zero only if a Blocker issue is present.
        #[arg(long, conflicts_with_all = ["dry_run", "at"])]
        check: bool,
        /// Single-use override token (issued by a previous failed
        /// `--check`) to bypass a Blocker.
        #[arg(long, value_name = "TOKEN")]
        override_safety: Option<String>,
        /// Skip LLM-backed safety checks (answer-coverage). Useful when
        /// the daemon's LLM is a rate-limited cloud model. Only honored
        /// with `--check`.
        #[arg(long, requires = "check")]
        no_llm: bool,
    },
    /// Cancel a previously-scheduled send. The draft itself is preserved.
    Unsend {
        /// Draft ID with a scheduled send to cancel
        draft_id: String,
        #[arg(long)]
        account: Option<String>,
    },

    /// Archive a message (remove from inbox)
    Archive {
        /// Message ID(s). If omitted, reads IDs from stdin when stdin is piped.
        #[arg(value_name = "MESSAGE_ID", conflicts_with = "search")]
        message_ids: Vec<String>,
        /// Operate on the newest messages matching a search query, up to 1,000.
        /// The command says before acting when more than 1,000 match; add
        /// --all to act on every match.
        #[arg(long)]
        search: Option<String>,
        #[arg(long)]
        account: Option<String>,
        /// Skip confirmation
        #[arg(long)]
        yes: bool,
        /// Show what would happen
        #[arg(long)]
        dry_run: bool,
        /// Submit in the background; query the retained ID with `mxr archive-operation`.
        #[arg(long = "async")]
        async_job: bool,
        #[command(flatten)]
        bulk: BulkAllArgs,
        #[arg(
            long,
            hide_possible_values = true,
            help = "Output format: table, json, jsonl, ids"
        )]
        format: Option<OutputFormat>,
    },
    /// Query retained Archive outcomes, or submit the exact retained review.
    ArchiveOperation {
        operation_id: Option<String>,
        #[arg(long)]
        submit: bool,
        #[arg(
            long,
            hide_possible_values = true,
            help = "Output format: table, json, jsonl, ids"
        )]
        format: Option<OutputFormat>,
    },
    /// Mark message as read and archive it
    #[command(name = "read-archive")]
    ReadArchive {
        #[arg(value_name = "MESSAGE_ID", conflicts_with = "search")]
        message_ids: Vec<String>,
        #[arg(long)]
        search: Option<String>,
        #[arg(long)]
        account: Option<String>,
        #[arg(long)]
        yes: bool,
        #[arg(long)]
        dry_run: bool,
        /// Run as a daemon-side background job and poll with `mxr jobs`.
        #[arg(long = "async")]
        async_job: bool,
        #[command(flatten)]
        bulk: BulkAllArgs,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
    /// Route queued messages to a target label, optionally marking read and archiving.
    Route {
        #[arg(value_name = "MESSAGE_ID", conflicts_with = "search")]
        message_ids: Vec<String>,
        #[arg(long)]
        search: Option<String>,
        #[arg(long)]
        account: Option<String>,
        #[arg(long = "to")]
        to_label: String,
        #[arg(long = "from-queue")]
        from_queue_label: String,
        #[arg(long)]
        archive: bool,
        #[arg(long)]
        yes: bool,
        #[arg(long)]
        dry_run: bool,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
    /// Move message to trash
    Trash {
        #[arg(value_name = "MESSAGE_ID", conflicts_with = "search")]
        message_ids: Vec<String>,
        #[arg(long)]
        search: Option<String>,
        #[arg(long)]
        account: Option<String>,
        #[arg(long)]
        yes: bool,
        #[arg(long)]
        dry_run: bool,
        /// Run as a daemon-side background job and poll with `mxr jobs`.
        #[arg(long = "async")]
        async_job: bool,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
    /// Report message as spam
    Spam {
        #[arg(value_name = "MESSAGE_ID", conflicts_with = "search")]
        message_ids: Vec<String>,
        #[arg(long)]
        search: Option<String>,
        #[arg(long)]
        account: Option<String>,
        #[arg(long)]
        yes: bool,
        #[arg(long)]
        dry_run: bool,
        /// Run as a daemon-side background job and poll with `mxr jobs`.
        #[arg(long = "async")]
        async_job: bool,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
    /// Star a message
    Star {
        #[arg(value_name = "MESSAGE_ID", conflicts_with = "search")]
        message_ids: Vec<String>,
        #[arg(long)]
        search: Option<String>,
        #[arg(long)]
        account: Option<String>,
        #[arg(long)]
        yes: bool,
        #[arg(long)]
        dry_run: bool,
        /// Run as a daemon-side background job and poll with `mxr jobs`.
        #[arg(long = "async")]
        async_job: bool,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
    /// Unstar a message
    Unstar {
        #[arg(value_name = "MESSAGE_ID", conflicts_with = "search")]
        message_ids: Vec<String>,
        #[arg(long)]
        search: Option<String>,
        #[arg(long)]
        account: Option<String>,
        #[arg(long)]
        yes: bool,
        #[arg(long)]
        dry_run: bool,
        /// Run as a daemon-side background job and poll with `mxr jobs`.
        #[arg(long = "async")]
        async_job: bool,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
    /// Mark message as read
    #[command(name = "read")]
    MarkRead {
        #[arg(value_name = "MESSAGE_ID", conflicts_with = "search")]
        message_ids: Vec<String>,
        #[arg(long)]
        search: Option<String>,
        #[arg(long)]
        account: Option<String>,
        #[arg(long)]
        yes: bool,
        #[arg(long)]
        dry_run: bool,
        /// Run as a daemon-side background job and poll with `mxr jobs`.
        #[arg(long = "async")]
        async_job: bool,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
    /// Mark message as unread
    Unread {
        #[arg(value_name = "MESSAGE_ID", conflicts_with = "search")]
        message_ids: Vec<String>,
        #[arg(long)]
        search: Option<String>,
        #[arg(long)]
        account: Option<String>,
        #[arg(long)]
        yes: bool,
        #[arg(long)]
        dry_run: bool,
        /// Run as a daemon-side background job and poll with `mxr jobs`.
        #[arg(long = "async")]
        async_job: bool,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
    /// Apply a label to a message
    Label {
        /// Label name
        name: String,
        /// Message ID(s). If omitted, reads IDs from stdin when stdin is piped.
        #[arg(value_name = "MESSAGE_ID", conflicts_with = "search")]
        message_ids: Vec<String>,
        #[arg(long)]
        search: Option<String>,
        #[arg(long)]
        account: Option<String>,
        #[arg(long)]
        yes: bool,
        #[arg(long)]
        dry_run: bool,
        /// Run as a daemon-side background job and poll with `mxr jobs`.
        #[arg(long = "async")]
        async_job: bool,
        #[command(flatten)]
        bulk: BulkAllArgs,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
    /// Remove a label from a message
    Unlabel {
        /// Label name
        name: String,
        /// Message ID(s). If omitted, reads IDs from stdin when stdin is piped.
        #[arg(value_name = "MESSAGE_ID", conflicts_with = "search")]
        message_ids: Vec<String>,
        #[arg(long)]
        search: Option<String>,
        #[arg(long)]
        account: Option<String>,
        #[arg(long)]
        yes: bool,
        #[arg(long)]
        dry_run: bool,
        /// Run as a daemon-side background job and poll with `mxr jobs`.
        #[arg(long = "async")]
        async_job: bool,
        #[command(flatten)]
        bulk: BulkAllArgs,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
    /// Read or update custom IMAP keywords on a message
    Keywords {
        /// Message ID
        message_id: String,
        /// Replace all keywords with this list
        #[arg(long, num_args = 0..)]
        set: Option<Vec<String>>,
        /// Add one or more keywords
        #[arg(long)]
        add: Vec<String>,
        /// Remove one or more keywords
        #[arg(long)]
        remove: Vec<String>,
        /// Clear all keywords on the message
        #[arg(long, conflicts_with = "set")]
        clear: bool,
        #[arg(long, value_enum)]
        format: Option<OutputFormat>,
    },
    /// Move message to a label/folder
    #[command(name = "move")]
    MoveMsg {
        /// Target label
        label: String,
        /// Message ID(s). If omitted, reads IDs from stdin when stdin is piped.
        #[arg(value_name = "MESSAGE_ID", conflicts_with = "search")]
        message_ids: Vec<String>,
        #[arg(long)]
        search: Option<String>,
        #[arg(long)]
        account: Option<String>,
        #[arg(long)]
        yes: bool,
        #[arg(long)]
        dry_run: bool,
        /// Run as a daemon-side background job and poll with `mxr jobs`.
        #[arg(long = "async")]
        async_job: bool,
        #[arg(long)]
        format: Option<OutputFormat>,
    },

    /// Undo a recent destructive mutation by its id (~60s window).
    /// The mutation id is printed by `archive`, `trash`, `spam`,
    /// `mark-read`, `read-archive` and `desk done`; copy it from there.
    /// A job started with `--all` cannot be undone.
    Undo {
        mutation_id: String,
        /// Show which undo would run without mutating state.
        #[arg(long)]
        dry_run: bool,
        #[arg(long)]
        format: Option<OutputFormat>,
    },

    /// List or inspect background jobs (large batch mutations, progress, undo ids).
    ///
    /// Job history is persisted locally and survives a daemon restart; the
    /// most recent jobs are retained. A job still running when the daemon
    /// stops is marked failed ("interrupted") at the next start, with the
    /// counts it had reached. An `--all` job shows its first failures and when
    /// it is waiting out a provider rate limit.
    Jobs {
        /// Optional job id to inspect. Omit to list recent jobs.
        job_id: Option<String>,
        #[arg(long)]
        format: Option<OutputFormat>,
    },

    /// Snooze a message until a specified time
    Snooze {
        #[arg(value_name = "MESSAGE_ID", conflicts_with = "search")]
        message_ids: Vec<String>,
        /// When to resurface, in local time: `tomorrow`, `tonight`,
        /// `weekend`, `fri 3`, `tue 9am`, `next week`, `3 oct`, `in 2h`, `3d`,
        /// or RFC3339 (`2026-06-01T15:00:00Z`). Preview with `mxr time`.
        #[arg(long)]
        until: String,
        #[arg(long)]
        search: Option<String>,
        #[arg(long)]
        account: Option<String>,
        #[arg(long)]
        yes: bool,
        #[arg(long)]
        dry_run: bool,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
    /// Unsnooze a message
    Unsnooze {
        #[arg(value_name = "MESSAGE_ID", conflicts_with = "all")]
        message_ids: Vec<String>,
        #[arg(long)]
        account: Option<String>,
        /// Unsnooze all
        #[arg(long)]
        all: bool,
        /// Show which messages would be unsnoozed without performing the mutation
        #[arg(long)]
        dry_run: bool,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
    /// List snoozed messages
    Snoozed {
        #[arg(long)]
        account: Option<String>,
        #[arg(long)]
        format: Option<OutputFormat>,
    },

    /// Unsubscribe from a mailing list.
    ///
    /// Positional argument accepts either a message id (uses the
    /// List-Unsubscribe header on that exact message) or an email
    /// address (`alice@example.com`). An address sends one request, from
    /// the newest message from that sender with a usable List-Unsubscribe
    /// method. On the same date, one-click beats a link, and a link beats
    /// mailto. Several addresses each get their own request. A sender
    /// that runs several lists needs one message id per list. `--dry-run`
    /// shows the requests before anything is sent. Combine with `--search`
    /// to scope an address to a label or date range.
    Unsubscribe {
        #[arg(value_name = "MESSAGE_ID_OR_ADDRESS")]
        message_ids: Vec<String>,
        #[arg(long)]
        yes: bool,
        /// Scope an address's unsubscribe to matching mail. Not with --purge, which acts on all the sender's newsletters.
        #[arg(long, conflicts_with = "purge")]
        search: Option<String>,
        #[arg(long)]
        account: Option<String>,
        #[arg(long)]
        dry_run: bool,
        /// Unsubscribe, then mark read and archive the sender's newsletters. Other mail from the address stays.
        #[arg(long, alias = "archive-all")]
        purge: bool,
        /// With --purge, archive all the sender's mail if there is no way to unsubscribe.
        #[arg(long, requires = "purge")]
        archive_on_no_method: bool,
        /// With --purge, unsubscribe using the previewed method and keep existing mail.
        #[arg(long, requires = "purge", conflicts_with = "archive_on_no_method")]
        keep_mail: bool,
        /// Commit an earlier --purge --dry-run preview exactly once. Requires --yes.
        #[arg(long, requires_all = ["purge", "yes"], conflicts_with = "dry_run")]
        preview_token: Option<String>,
        #[arg(long)]
        format: Option<OutputFormat>,
    },

    /// Open message in browser. Pass a positional ID or `--search QUERY`
    /// (with `--first` for the latest match, or `--limit N` plus `--yes`
    /// to open many tabs at once).
    Open {
        message_id: Option<String>,
        #[arg(long, conflicts_with = "message_id")]
        search: Option<String>,
        #[arg(long)]
        account: Option<String>,
        #[arg(long, requires = "search", conflicts_with = "limit")]
        first: bool,
        #[arg(long, requires = "search")]
        limit: Option<u32>,
        /// Required when `--search` resolves to more than one match.
        /// Confirms you actually want N browser tabs.
        #[arg(long)]
        yes: bool,
    },

    /// Manage message attachments
    Attachments {
        #[command(subcommand)]
        action: AttachmentAction,
    },
    /// Inspect and respond to calendar invites in email
    Invite {
        #[command(subcommand)]
        action: InviteAction,
    },
    /// List calendar invites found in email
    Invites {
        #[command(subcommand)]
        action: InvitesAction,
    },
    /// Configuration management
    Config {
        #[command(subcommand)]
        action: Option<ConfigAction>,
    },
    /// Show version
    Version,
    /// Generate shell completions
    Completions { shell: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Subcommand)]
pub enum WebAction {
    /// Print the access key that connects a browser to the local web app.
    /// Anyone who has it can open your mail.
    Key,
    /// Stop the detached local web bridge started by `mxr web`.
    Stop,
}

#[derive(Debug, Clone, Subcommand)]
pub enum ChimesAction {
    /// Show current chime settings
    Status,
    /// Turn notification chimes on
    Enable,
    /// Turn notification chimes off
    Disable,
    /// Set the sound for one event
    Set {
        #[arg(value_enum)]
        event: ChimeEventArg,
        #[arg(value_enum)]
        sound: ChimeSoundArg,
    },
    /// Play the configured sound for one event
    Test {
        #[arg(value_enum)]
        event: ChimeEventArg,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum ChimeEventArg {
    #[value(name = "new-mail", alias = "new_mail")]
    NewMail,
    Sent,
    Archived,
    Trashed,
    Spam,
    Snoozed,
    Unsnoozed,
    Reminder,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum ChimeSoundArg {
    None,
    Bell,
    Glass,
    Pop,
    Sent,
    Archive,
    Thud,
    Alert,
}

#[derive(Subcommand)]
pub enum SavedAction {
    /// List saved searches
    List,
    /// Add a saved search
    Add {
        name: String,
        query: String,
        #[arg(long, value_enum)]
        mode: Option<SearchModeArg>,
    },
    /// Delete a saved search
    Delete { name: String },
    /// Run a saved search
    Run { name: String },
}

#[derive(Debug, Clone, Subcommand)]
pub enum ScreenerAction {
    /// Show senders waiting for a decision (default if no subcommand): the
    /// ones the Screener count counts, first seen in the last 14 days
    Queue {
        /// Most senders listed with --all-senders; the default lists every
        /// sender the Screener count counts
        #[arg(long, default_value = "100")]
        limit: u32,
        /// Every sender without a decision, in any folder, however old
        #[arg(long)]
        all_senders: bool,
    },
    /// List all existing decisions
    List,
    /// Allow this sender into the inbox
    Allow {
        sender_email: String,
        /// Optional provider label to apply on ingest
        #[arg(long)]
        label: Option<String>,
    },
    /// Auto-trash and mark-read this sender's mail on ingest
    Deny {
        sender_email: String,
        #[arg(long)]
        label: Option<String>,
    },
    /// Put this sender in Newsletters (kept off the desk)
    Feed {
        sender_email: String,
        #[arg(long)]
        label: Option<String>,
    },
    /// Put this sender in Notices (kept off the desk)
    PaperTrail {
        sender_email: String,
        #[arg(long)]
        label: Option<String>,
    },
    /// Clear an existing decision
    Clear { sender_email: String },
}

#[derive(Debug, Clone, Subcommand)]
pub enum DemoAction {
    /// Exit demo mode: shut down the demo daemon and remove the active marker.
    /// Real-profile commands resume on the next invocation.
    Stop,
    /// Show whether demo mode is active and where its profile lives.
    Status,
    /// Wipe the demo profile (config + data) so the next `mxr demo` re-seeds
    /// from scratch.
    Reset,
}

#[derive(Debug, Clone, Subcommand)]
pub enum DraftsAction {
    /// Ensure one canonical local reply draft exists for the message's conversation.
    Reply {
        message_id: String,
        #[arg(long, conflicts_with = "single")]
        all: bool,
        #[arg(long, conflicts_with = "all")]
        single: bool,
        /// Preview the selected or newly prepared draft without saving it.
        #[arg(long)]
        dry_run: bool,
    },
    /// Change a saved reply between reply and reply-all while preserving its content.
    #[command(group = clap::ArgGroup::new("audience").required(true).args(["all", "single"]))]
    Audience {
        draft_id: String,
        #[arg(long, conflicts_with = "single")]
        all: bool,
        #[arg(long, conflicts_with = "all")]
        single: bool,
        #[arg(long, required = true)]
        expected_revision: i64,
        /// Preview the exact recipient selection without saving it.
        #[arg(long)]
        dry_run: bool,
    },
    /// Upload client-local files as immutable resources and attach to a saved draft.
    Attach {
        draft_id: String,
        #[arg(required = true)]
        files: Vec<PathBuf>,
        /// Revision shown by the draft preview; stale edits fail before uploading.
        #[arg(long, required_unless_present = "dry_run")]
        expected_revision: Option<i64>,
        /// Preview filenames and sizes; creates no draft or resource.
        #[arg(long)]
        dry_run: bool,
    },
    /// Show all drafts (default if no subcommand)
    List,
    /// Show drafts scheduled to send later that have not gone out yet,
    /// soonest first. Review first, then schedule with `mxr send <draft-id> --expected-revision <revision> --expected-workspace '<owner-json>' --at <TIME>`;
    /// cancel with `mxr unsend <draft-id>`.
    Scheduled,
    /// Show drafts that look orphaned mid-send (status `'sending'`,
    /// stale heartbeat). Query their send outcomes before taking action;
    /// uncertain submissions cannot be reset or automatically retried.
    Recover,
    /// Compatibility check for an orphaned draft. Refuses unresolved
    /// send outcomes; never resets a potentially accepted send.
    Resume {
        /// Draft ID to resume.
        draft_id: String,
    },
    /// Permanently delete a draft and its linked provider draft, if present.
    /// `discard` remains as an alias for compatibility with earlier releases.
    #[command(visible_alias = "discard")]
    Delete {
        /// Draft ID to delete.
        draft_id: String,
        /// Show the exact draft that would be deleted without deleting it.
        #[arg(long)]
        dry_run: bool,
    },
    /// Link a local draft to the account's provider draft mailbox. The first
    /// push creates it; later edits and pushes update the same provider draft.
    Push {
        /// Local draft ID to link or update at the provider.
        draft_id: String,
        /// Show the exact draft and provider without creating or updating it.
        #[arg(long)]
        dry_run: bool,
    },
    /// Edit an existing draft in place under the same draft id.
    ///
    /// Opens `$EDITOR` when no field flags are supplied. Passing any field flag
    /// patches only those fields non-interactively and preserves the rest.
    Edit {
        /// Draft ID to edit.
        draft_id: String,
        /// Replace To recipient(s), comma-separated (pass "" to clear).
        #[arg(long)]
        to: Option<String>,
        /// Replace CC recipient(s), comma-separated (pass "" to clear).
        #[arg(long)]
        cc: Option<String>,
        /// Replace BCC recipient(s), comma-separated (pass "" to clear).
        #[arg(long)]
        bcc: Option<String>,
        /// Replace subject line.
        #[arg(long)]
        subject: Option<String>,
        /// Replace message body with this markdown string.
        #[arg(long, conflicts_with = "body_stdin")]
        body: Option<String>,
        /// Read replacement message body from stdin.
        #[arg(long, conflicts_with = "body")]
        body_stdin: bool,
        /// Replace From address override (pass "" to clear to account primary).
        #[arg(long)]
        from: Option<String>,
        /// Append file path(s) to draft attachments (repeatable).
        #[arg(long, action = clap::ArgAction::Append)]
        attach: Vec<PathBuf>,
        /// Preview the patched draft without saving changes.
        #[arg(long)]
        dry_run: bool,
    },
    SyncStatus {
        draft_id: Option<String>,
    },
    Retry {
        draft_id: String,
    },
    #[command(group = clap::ArgGroup::new("resolution").required(true).args(["keep_local", "keep_remote"]))]
    Resolve {
        draft_id: String,
        #[arg(long, conflicts_with = "keep_remote")]
        keep_local: bool,
        #[arg(long, conflicts_with = "keep_local")]
        keep_remote: bool,
        #[arg(long, required_unless_present = "dry_run")]
        expected_revision: Option<i64>,
        #[arg(long)]
        dry_run: bool,
    },
}

#[derive(Debug, Clone, Default)]
pub struct DraftsEditOptions {
    pub draft_id: String,
    pub account: Option<String>,
    pub to: Option<String>,
    pub cc: Option<String>,
    pub bcc: Option<String>,
    pub subject: Option<String>,
    pub body: Option<String>,
    pub body_stdin: bool,
    pub from: Option<String>,
    pub attach: Vec<PathBuf>,
    pub dry_run: bool,
    pub format: Option<OutputFormat>,
}

impl DraftsEditOptions {
    pub fn is_non_interactive(&self) -> bool {
        self.to.is_some()
            || self.cc.is_some()
            || self.bcc.is_some()
            || self.subject.is_some()
            || self.body.is_some()
            || self.body_stdin
            || self.from.is_some()
            || !self.attach.is_empty()
            || self.dry_run
    }
}

#[derive(Debug, Clone, Subcommand)]
pub enum ClassifyAction {
    /// Count stored fallback decisions, grouped by home, sender kind and rule.
    Report {
        #[arg(long, default_value_t = 1000)]
        limit: u32,
    },
    /// Grade the mail already in this mailbox against labelled scenarios:
    /// how often today's rules agree on who sent it, which mode it goes to
    /// and whether it makes a record; for what an email asks of you,
    /// precision and recall per kind of ask and how often the amount, due
    /// date and counterparty are exactly right; and every email they get
    /// wrong. Read-only and local. Run `mxr demo` first to get mail with
    /// labels.
    Eval {
        /// Which labelled set to grade against.
        #[arg(long, value_enum, default_value_t = ClassifySetArg::Quick)]
        set: ClassifySetArg,
        /// Compare homes with a policy version actually retained in this mailbox.
        #[arg(long)]
        compare: Option<String>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum DraftEvalSetArg {
    /// Your most recent replies, replayed.
    Mine,
    /// The labelled compose corpus, graded check by check.
    Quick,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum ClassifySetArg {
    /// The labelled demo mail and every near-miss twin.
    Quick,
    /// Every labelled email in the mailbox: on the 50,000-message demo, the
    /// labelled demo mail and all of the generated mail, with held-out
    /// phrasings reported on their own line. Takes up to a minute.
    Full,
}

#[derive(Debug, Clone, Subcommand)]
pub enum ComposeAction {
    /// List models available to compose under compose routing and privacy policy.
    Models {
        #[arg(long)]
        format: Option<OutputFormat>,
    },
    /// Ask for writing help and read the proposal. Nothing in the draft changes
    /// until you accept it with `mxr compose apply`.
    ///
    /// With nothing typed the model writes the message; with text it finishes
    /// it, keeping your sentences and adding what the message still needs
    /// (greeting, sign-off, an answer to each question you haven't covered);
    /// with a selection it rewrites only that part. Anything only you can
    /// decide comes back as a `[[?: ...]]` gap, and a draft with a gap can't be
    /// sent. Calls your LLM once; takes as long as the model does.
    Assist(Box<ComposeAssistArgs>),
    /// Write an accepted proposal into a stored draft. Refused if the draft's
    /// text has changed since the proposal was made. Signature and forward
    /// header stay as they are.
    Apply {
        /// Proposal id from `mxr compose assist`; proposals last 30 minutes.
        proposal_id: String,
        /// The stored draft to write into.
        #[arg(long, value_name = "DRAFT_ID")]
        draft: String,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
}

#[derive(Debug, Clone, clap::Args)]
#[command(group = clap::ArgGroup::new("target").required(true).multiple(false))]
#[command(group = clap::ArgGroup::new("action").multiple(false))]
pub struct ComposeAssistArgs {
    /// Help with a stored draft. Its text is used unless `--text` is given.
    #[arg(long, value_name = "DRAFT_ID", group = "target")]
    pub draft: Option<String>,
    /// Help with a reply to this message.
    #[arg(long = "reply-to", value_name = "MESSAGE_ID", group = "target")]
    pub reply_to: Option<String>,
    /// With `--reply-to`: the reply goes to everyone.
    #[arg(long, requires = "reply_to")]
    pub all: bool,
    /// Help with a note forwarding this message; needs `--to`.
    #[arg(long, value_name = "MESSAGE_ID", group = "target", requires = "to")]
    pub forward: Option<String>,
    /// Help with a new message; needs `--account`, `--to` and `--subject`.
    #[arg(long = "new", group = "target", requires_all = ["account", "to", "subject"])]
    pub new_message: bool,
    /// With `--new`: the account to write from (name, email or id).
    #[arg(long, requires = "new_message")]
    pub account: Option<String>,
    /// With `--forward` or `--new`: who it goes to (comma-separated or repeated).
    #[arg(long, value_delimiter = ',')]
    pub to: Vec<String>,
    /// With `--new`: the subject line.
    #[arg(long, requires = "new_message")]
    pub subject: Option<String>,
    /// The text you have typed so far: a file path, or `-` for stdin. Only your
    /// own text, with no signature or forward header. Empty or absent means
    /// nothing typed (except with `--draft`, which reads the stored draft).
    #[arg(long, value_name = "PATH")]
    pub text: Option<String>,
    /// Work on part of the text only, as byte offsets `START..END` that fall
    /// between whole characters.
    #[arg(long, value_name = "START..END")]
    pub select: Option<String>,
    /// Write the whole message, ignoring any text.
    #[arg(long, group = "action")]
    pub write: bool,
    /// Keep what is typed and add what the message still needs.
    #[arg(long, group = "action")]
    pub finish: bool,
    /// Fix and tighten what is typed without adding to it.
    #[arg(long, group = "action")]
    pub polish: bool,
    /// What you want said or changed, in your words.
    #[arg(long, value_name = "TEXT")]
    pub instruction: Option<String>,
    /// Use one configured model for this draft only.
    #[arg(long, value_name = "MODEL_ID")]
    pub model: Option<String>,
    /// Revise an earlier proposal: the instruction is applied to it. Your own
    /// text stays what `--text` (or the stored draft) says.
    #[arg(long, value_name = "PROPOSAL_ID")]
    pub revise: Option<String>,
    /// Make it shorter.
    #[arg(long)]
    pub shorter: bool,
    /// Make it warmer.
    #[arg(long)]
    pub warmer: bool,
    /// Make it more formal.
    #[arg(long = "formal")]
    pub more_formal: bool,
    /// Fix typos, spelling and grammar only.
    #[arg(long)]
    pub proofread: bool,
    #[arg(long)]
    pub format: Option<OutputFormat>,
}

#[derive(Debug, Clone, Subcommand)]
pub enum DraftAction {
    /// Refine an existing local draft.
    Refine {
        draft_id: String,
        #[arg(long)]
        shorter: bool,
        #[arg(long)]
        warmer: bool,
        #[arg(long = "more-formal")]
        more_formal: bool,
        #[arg(long = "less-emoji")]
        less_emoji: bool,
        #[arg(long = "add-context")]
        add_context: Option<String>,
    },
    /// Measure drafting with your LLM. Nothing is saved or sent.
    ///
    /// With --set mine (the default), replay your most recent replies: draft each one from
    /// what was known just before you replied and compare it with what you sent
    /// (greeting, sign-off, length, invented numbers). With --set quick, draft
    /// each labelled compose case and grade it against what that case required
    /// (kept sentences, answers, gaps, invented numbers, length, leftovers).
    /// Calls your drafting LLM once per case. --rewrite also runs the configured
    /// humanizer rewrite stage for each replay. Uses --account with --set mine.
    Eval {
        /// How many replies to replay, at most 50 (--set mine only).
        #[arg(long, default_value_t = 10)]
        limit: u32,
        /// Which cases to draft.
        #[arg(long, value_enum, default_value_t = DraftEvalSetArg::Mine)]
        set: DraftEvalSetArg,
        /// Allow the configured humanizer rewrite stage for each replay.
        /// Runs only when humanizer and auto-fix are enabled and the draft
        /// scores below the threshold. Skipped rewrites are not marked.
        #[arg(long)]
        rewrite: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum ThreadsSort {
    /// Latest message first (default).
    #[value(name = "latest-desc", alias = "date-desc")]
    DateDesc,
    /// Oldest message first.
    #[value(name = "date-asc")]
    DateAsc,
}

impl From<ThreadsSort> for mxr_core::types::SortOrder {
    fn from(value: ThreadsSort) -> Self {
        match value {
            ThreadsSort::DateDesc => Self::DateDesc,
            ThreadsSort::DateAsc => Self::DateAsc,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum VoiceRegisterArg {
    Casual,
    Neutral,
    Formal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum DraftLengthArg {
    Short,
    Medium,
    Long,
}

#[derive(Debug, Clone, Subcommand)]
pub enum SnippetsAction {
    /// List all snippets (default if no subcommand)
    List,
    /// Create or update a snippet inline
    Set {
        /// Short keyword (no spaces). Used after `;` in compose.
        name: String,
        /// Snippet body. Use `{var_name}` for placeholders.
        body: String,
        /// Comma-separated list of declared `{var}` placeholders.
        #[arg(long)]
        vars: Option<String>,
    },
    /// Delete a snippet by name
    Remove { name: String },
}

const TODO_LONG_ABOUT: &str = "Things email asked you to do, ordered by when to act.

Each row is one thing to do, written as what to do rather than the email's subject (\"Pay council tax\"), with who it's for, how much, when to act and when it's due. A row shows up on the day you should start on it: a bill three days before it's due, a renewal two weeks before, a verify link at once. Bills, failed payments, renewals, sign and verify requests, invites and the promises you made land here. A payment collected by direct debit or card on file is not a to-do; a failed one is.

With no subcommand, prints the runway: Now, Coming up by week, Later, Whenever and Done this week.";

#[derive(Debug, Clone, Copy, clap::ValueEnum)]
pub enum TodoCorrectionArg {
    NotATodo,
    NotMine,
    AlreadyDone,
    WrongDetails,
}

#[derive(Debug, Clone, Subcommand)]
pub enum TodoAction {
    /// Link tasks with the optional ms-todo CLI and keep shared fields in sync.
    #[command(alias = "ms-todo")]
    Microsoft {
        #[command(subcommand)]
        action: TodoMicrosoftAction,
    },
    /// The runway (the default), or every row in one state.
    List {
        /// The Expired list: rows past their window or let go. Undo restores one.
        #[arg(long, conflicts_with = "state")]
        expired: bool,
        /// Every row in this state instead of the runway.
        #[arg(long, value_enum)]
        state: Option<TodoStateArg>,
        /// Rows to list with --expired or --state.
        #[arg(long, default_value_t = 200)]
        limit: u32,
    },
    /// Where each field of a to-do came from: data the sender put in the
    /// email, a pattern in its text, the lead-time table, a model, or you.
    Why { todo_id: String },
    /// Extract payment details and references from the source email and
    /// attached PDFs with verbatim provenance.
    #[command(alias = "pay-details")]
    PaymentDetails { todo_id: String },
    /// Review a later email's resolution offer. Defaults to a read-only preview.
    Resolve {
        todo_id: String,
        suggestion_id: String,
        #[arg(value_enum, default_value_t = TodoResolutionActionArg::Preview)]
        action: TodoResolutionActionArg,
        /// Validate the selected action without applying it.
        #[arg(long)]
        dry_run: bool,
    },
    /// Tick off to-dos.
    Done {
        #[arg(value_name = "TODO_ID", required = true)]
        todo_ids: Vec<String>,
        /// Show what would change without changing anything.
        #[arg(long)]
        dry_run: bool,
    },
    /// Reopen to-dos you ticked off, marked not a to-do, or that expired.
    /// A reopened row is yours: it never expires again.
    Undo {
        #[arg(value_name = "TODO_ID", required = true)]
        todo_ids: Vec<String>,
        #[arg(long)]
        dry_run: bool,
    },
    /// Not a to-do: kept as a correction and never shown again.
    Dismiss {
        #[arg(value_name = "TODO_ID", required = true)]
        todo_ids: Vec<String>,
        #[arg(long)]
        dry_run: bool,
    },
    /// Record one of four durable correction reasons.
    Correct {
        todo_id: String,
        #[arg(value_enum)]
        reason: TodoCorrectionArg,
        #[arg(value_name = "FIELD=VALUE")]
        edits: Vec<String>,
        #[arg(long)]
        dry_run: bool,
    },
    /// Undo a correction using its returned token, preserving newer edits.
    UndoCorrection {
        todo_id: String,
        correction_id: String,
        #[arg(long)]
        dry_run: bool,
    },
    /// Show a to-do on your own date ("mon 9am", "in 3d", "fri"). The due
    /// date stays as it is.
    Snooze {
        todo_id: String,
        /// When it should show up.
        #[arg(value_name = "WHEN", required_unless_present = "clear", num_args = 1..)]
        when: Vec<String>,
        /// Go back to the date mxr worked out.
        #[arg(long, conflicts_with = "when")]
        clear: bool,
        #[arg(long)]
        dry_run: bool,
    },
    /// Correct a to-do: title, due, amount, counterparty or kind, as
    /// field=value. The row is yours from then on.
    Edit {
        todo_id: String,
        #[arg(value_name = "FIELD=VALUE", required = true)]
        edits: Vec<String>,
        #[arg(long)]
        dry_run: bool,
    },
    /// Add a to-do from a message yourself.
    Add {
        /// The message it's about.
        #[arg(long = "from", value_name = "MESSAGE_ID")]
        message_id: String,
        /// What to do, starting with the verb: "Send the signed form".
        #[arg(long)]
        title: String,
        /// When it's due: "fri", "9 oct", "in 2w".
        #[arg(long)]
        due: Option<String>,
        /// bill, renewal, sign, rsvp, promise, other, ... (default other).
        #[arg(long)]
        kind: Option<String>,
        #[arg(long)]
        dry_run: bool,
    },
    /// The first run's one-time catch-up: older to-dos, from before mxr
    /// sorted your mail, that might need you. Keep or let go of each.
    Catchup {
        /// Keep these: they join the runway and are yours from then on.
        #[arg(long, value_name = "TODO_ID", num_args = 1.., conflicts_with_all = ["let_go", "let_go_all", "undecide"])]
        keep: Vec<String>,
        /// Let go of these: they join the Expired list.
        #[arg(long, value_name = "TODO_ID", num_args = 1.., conflicts_with_all = ["let_go_all", "undecide"])]
        let_go: Vec<String>,
        /// Let go of everything still in the catch-up.
        #[arg(long, conflicts_with = "undecide")]
        let_go_all: bool,
        /// Put rows you kept or let go back in the catch-up, undecided.
        #[arg(long, value_name = "TODO_ID", num_args = 1..)]
        undecide: Vec<String>,
        /// Show what would change without changing anything.
        #[arg(long)]
        dry_run: bool,
    },
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum TodoResolutionActionArg {
    Preview,
    Accept,
    Dismiss,
    Undo,
}

#[derive(Debug, Clone, Subcommand)]
pub enum TodoMicrosoftAction {
    /// Whether ms-todo is installed on the machine running the daemon.
    Status,
    /// Create a Microsoft task and link title, due date, schedule and status both ways.
    Link {
        todo_id: String,
        /// The fingerprint from the exact --dry-run preview you reviewed.
        #[arg(long, required_unless_present = "dry_run", conflicts_with = "dry_run")]
        fingerprint: Option<String>,
        /// Show the exact link and shared fields without running ms-todo.
        #[arg(long)]
        dry_run: bool,
    },
    /// Reconcile one linked task, or all links. Conflicting edits are preserved for review.
    Sync {
        todo_id: Option<String>,
        /// Read the cached Microsoft task and show changes without applying them.
        #[arg(long)]
        dry_run: bool,
    },
}

const UPDATES_LONG_ABOUT: &str = "Notifications gathered twice a day. Read the digest, then let go.

Automated mail is gathered into a digest at fixed cuts, 08:00 and 16:30 by default (`notices.cuts` in config, one to four times). Each source is one line with its latest fact, the numbers it quotes and, where the previous message of the same kind quoted the same unit, the change, computed by code. Lines sort into Needs a look, Changed and Routine. Parcels, builds and incidents show where they are now. A new sign-in, a failed payment or a delivery problem can create a to-do only with a verified receiving verdict, trusted receipt and independent prior-source history. Current live adapters cannot attest that boundary, so alerts remain suggestions with an explanation. Automatic alert creation is controlled by `notices.auto_todo_alerts` (default on). One-time codes, sign-in alerts and offers expire and never show past their window.

With no subcommand, prints the latest digest and what arrived since.";

#[derive(Debug, Clone, Subcommand)]
pub enum UpdatesAction {
    /// Let go of the digest: every update in the cut leaves Notices, and
    /// what no other mode holds is archived at your provider. Prints the
    /// preview, then lets go of exactly that set; mail that arrives after
    /// the cut stays. Prints an undo id for `mxr undo`.
    LetGo {
        /// Only this source, as the digest names it ("github.com/acme/api").
        #[arg(long)]
        source: Option<String>,
        /// Show what would be let go without changing anything.
        #[arg(long)]
        dry_run: bool,
    },
    /// Tune a source: every-digest, changes-only, muted or breakthrough
    /// (every message at the top of Needs a look with a suggested to-do).
    #[command(alias = "tune")]
    Source {
        /// A source key as the digest prints it, or an address it sends from.
        source: String,
        /// every-digest, changes-only, muted or breakthrough.
        setting: String,
        #[arg(long)]
        dry_run: bool,
    },
    /// Count what the automatic alert to-do rule would do on your own mail.
    /// Reads the local store read-only, without the daemon, and prints counts
    /// by outcome and reason: no senders, subjects or bodies. Run it to see
    /// how often a new sign-in or failed-payment alert would become a to-do
    /// by itself, and why the rest would not.
    AlertAudit,
}

const ARRIVALS_LONG_ABOUT: &str = "Where every email that arrived went, counted once each.

The same line as Now: every inbound email first seen since Now was last opened (at most 24 hours back), counted by the mode it is in. The counts sum to the total; Todos and Records are \"also\" and never added. `mxr arrivals list --mode newsletters` lists the emails behind a count. Reading the line here never starts a visit to Now.

People you've written to always reach Messages when the mail is addressed to you, whatever list it came through.";

const CODE_LONG_ABOUT: &str = "The one-time code from your latest sign-in email, ready to paste.

mxr reads the codes that verification, login and two-factor emails give you (\"Your verification code is 482913\", \"G-123456 is your Google code\") by rules, never by a model, in any folder but Trash and Spam. A code counts as current for the lifetime the email states, else ten minutes. Promo, gift, booking and branch codes are never one-time codes.

By default it prints the newest current code. --copy also puts it on the clipboard, saying so on stderr so stdout stays the code. --all lists the codes from the last day, expired ones marked. When stdout is not a terminal the output is JSON; --format ids prints the code alone.

Examples:
  mxr code --copy
  mxr code --format ids | pbcopy
  mxr code --all";

const NOW_LONG_ABOUT: &str = "The few things that need you now, from every mode.

Four sections in a fixed order, at most three items each: People (whose turn it is, from Messages), Due soon (Todos' Now band, by act-by), one Notices card, and one thing to read after 17:00. Each section says how many more are in its mode. `mxr desk` still lists every lane in full.";

const MESSAGES_LONG_ABOUT: &str = "Conversations that need your attention, one row per person. Reply or mark done.

By default, only actionable topics appear: unanswered directed requests and due reminders you explicitly set. Recent, unread, pinned, archived and sent-only mail do not qualify just because they exist. Use `mxr messages list --turn all` for All conversations, including history in Recent and Quiet; `messages person EMAIL` also retains that person's history. Each row is a person, merged across their addresses; a group thread is its own row. The preview is what they asked, from the conversation's gist when one is cached, else their latest new text.";

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum MessagesTurnArg {
    /// All conversations, including archived and sent-only history.
    All,
    /// Your turn.
    Mine,
    /// Waiting on them.
    Theirs,
}

#[derive(Debug, Clone, Subcommand)]
pub enum MessagesAction {
    /// Conversations needing attention (the default), or an explicit history view.
    List {
        /// Explicit view: all conversations, your turn, or waiting on them.
        #[arg(long, value_enum)]
        turn: Option<MessagesTurnArg>,
        /// Only rows with a message from them you haven't read.
        #[arg(long)]
        unread: bool,
        /// Only rows where your turn has run past your usual pace with them.
        #[arg(long)]
        past_pace: bool,
        /// Rows to list in Recent and Quiet; totals count them all.
        #[arg(long, default_value_t = 50)]
        limit: u32,
    },
    /// One person's page: how you know them, every topic, and the selected
    /// topic as a conversation of what each message newly says.
    #[command(visible_alias = "show")]
    Person {
        /// An address, or a row id from `mxr messages --format ids`.
        person: String,
        /// The conversation to show, by thread id. Defaults to the one whose
        /// turn it is, else the latest.
        #[arg(long, value_name = "THREAD_ID")]
        topic: Option<String>,
    },
    /// Got it: reply with a short acknowledgement in your usual greeting
    /// and sign-off for that person. --dry-run prints the exact text.
    Ack {
        /// The conversation's thread id.
        thread_id: String,
        /// Print the exact text without sending it.
        #[arg(long)]
        dry_run: bool,
    },
    /// Make several addresses one person, by hand. mxr only ever suggests a
    /// merge (same name, you've written to both); --suggestions lists them.
    Merge {
        /// The person's main address.
        #[arg(required_unless_present = "suggestions")]
        into: Option<String>,
        /// Addresses to merge in.
        addresses: Vec<String>,
        /// List the merges mxr suggests instead.
        #[arg(long, conflicts_with = "dry_run")]
        suggestions: bool,
        /// Show the person it would make without changing anything.
        #[arg(long)]
        dry_run: bool,
    },
    /// Take an address back out of the person it was merged into.
    Split {
        address: String,
        #[arg(long)]
        dry_run: bool,
    },
}

#[derive(Debug, Clone, Subcommand)]
pub enum KeysAction {
    /// What a key does, in each client; with --context, what it does there.
    Explain {
        /// The key as mxr spells it, such as e, g i or Mod+k.
        key: String,
    },
    /// Check keys.toml and name everything mxr would ignore in it.
    Check {
        /// The file to check; defaults to keys.toml beside your config.
        file: Option<std::path::PathBuf>,
    },
    /// Give an action its own keys in the TUI and the web app, in keys.toml.
    /// Writes nothing when a key belongs to another action.
    Set {
        /// The action id, such as mail.archive; `mxr keys` lists them.
        action: String,
        /// Its keys, primary first, spelled as `mxr keys` prints them.
        #[arg(required_unless_present = "none")]
        keys: Vec<String>,
        /// Leave the action without a key; the palette still runs it.
        #[arg(long, conflicts_with = "keys")]
        none: bool,
        /// Show the change and any conflict; write nothing.
        #[arg(long)]
        dry_run: bool,
    },
    /// Give an action back its default keys.
    Reset {
        /// The action id, such as mail.archive.
        action: String,
        /// Show the change and any conflict; write nothing.
        #[arg(long)]
        dry_run: bool,
    },
    /// Turn every single-character shortcut on or off (WCAG 2.1.4).
    /// Modifier chords such as Mod+k, Escape, Enter and the arrows keep working.
    SingleKeys {
        state: SwitchArg,
        /// Show the change; write nothing.
        #[arg(long)]
        dry_run: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum SwitchArg {
    On,
    Off,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum KeyClientArg {
    Tui,
    Web,
}

#[derive(Debug, Clone, Subcommand)]
pub enum ModesAction {
    /// Calm the exact Todos or Notices revision you opened. Get the row id,
    /// account_id and seen_revision from `mxr todos` or `mxr notices` with
    /// `--format json`.
    Seen {
        #[arg(value_parser = [
            PossibleValue::new("todos").alias("todo"),
            PossibleValue::new("notices").alias("updates"),
        ])]
        mode: String,
        row_id: String,
        #[arg(long)]
        account: String,
        #[arg(long)]
        revision: String,
        #[arg(long)]
        dry_run: bool,
    },
    /// What a mode is for, what lands there, how it works, its keys and
    /// its hints. Every mode that has shipped when none is named.
    Explain {
        /// The mode, such as todos.
        mode: Option<String>,
    },
    /// Dismiss a hint in every client, as Esc or acting on its element
    /// does, or bring it back with --show. `mxr modes explain` lists the ids.
    Hint {
        /// The hint id, such as todo.runway.
        id: String,
        /// Show the hint again the next time its element is needed.
        #[arg(long)]
        show: bool,
    },
    /// The rail: Now, the five modes and Inbox, with each one's key and
    /// count, which are early versions, and the pages under More.
    Rail {
        /// Limit to one account; the default covers every account.
        #[arg(long)]
        account: Option<String>,
    },
    /// Which modes hold a conversation, and why.
    Why {
        /// A message in the conversation.
        #[arg(required_unless_present = "thread", conflicts_with = "thread")]
        message_id: Option<String>,
        /// The conversation's thread id instead.
        #[arg(long, value_name = "THREAD_ID")]
        thread: Option<String>,
    },
    /// Done here: the conversations leave one mode until someone writes
    /// again (in Todos, their open to-dos are ticked off, or only those
    /// named with --todo). When no other mode holds a conversation it is
    /// archived at your provider too, unless `modes.archive_on_last_done`
    /// is off. Prints what happened and an undo id for `mxr undo`.
    Done {
        /// Thread ids, as `mxr now --format ids` prints them.
        #[arg(required_unless_present = "sender")]
        thread_ids: Vec<String>,
        /// The mode to be done in: messages, todos, notices or newsletters.
        #[arg(long)]
        mode: String,
        /// Todos only: tick off just this to-do (repeat for more).
        #[arg(long = "todo", value_name = "TODO_ID")]
        todo_ids: Vec<String>,
        /// Notices or Newsletters: every conversation of this sender's there.
        #[arg(long, value_name = "EMAIL", requires = "account")]
        sender: Option<String>,
        /// The sender's account, with --sender.
        #[arg(long, value_name = "ACCOUNT_ID")]
        account: Option<String>,
        /// Show what done would change without changing anything.
        #[arg(long)]
        dry_run: bool,
    },
}

const RECORDS_LONG_ABOUT: &str = "Receipts, orders, bookings and documents. Ask for what you need.

One record per order, trip or bill, built from your mail, not one per email. An order's confirmation, dispatch and delivery are one record; bookings whose dates overlap form a trip; a run of bills from one issuer is a series. Records are filed from data the sender put in the email for apps to read (checked) and from labelled lines in the email (amounts and dates unchecked until you confirm them), from to-dos you tick off, from delivered parcels and by hand. Every field says where it came from.

With no subcommand, prints the ledger: one row per record, grouped by month with counts and totals, newest first.";

/// Filters shared by `mxr records list` and `mxr records export`.
#[derive(Debug, Clone, Default, clap::Args)]
pub struct RecordFilterArgs {
    /// Only these kinds: receipt, order, booking, invoice, statement,
    /// ticket, contract, warranty, account. Repeat or comma-separate.
    #[arg(long, value_delimiter = ',')]
    pub kind: Vec<String>,
    /// Only records from this issuer (the issuer page).
    #[arg(long)]
    pub issuer: Option<String>,
    /// Only this year, by the transaction's date.
    #[arg(long)]
    pub year: Option<i32>,
    /// At least this amount, like 100 or 99.50.
    #[arg(long)]
    pub min: Option<String>,
    /// At most this amount.
    #[arg(long)]
    pub max: Option<String>,
    /// Only records with a PDF.
    #[arg(long, conflicts_with = "no_pdf")]
    pub has_pdf: bool,
    /// Only records without a PDF.
    #[arg(long)]
    pub no_pdf: bool,
    /// Only records with an amount or date nobody has confirmed.
    #[arg(long, conflicts_with = "checked")]
    pub unchecked: bool,
    /// Only records whose amounts and dates are all confirmed.
    #[arg(long)]
    pub checked: bool,
    /// Only one trip or series, by its id.
    #[arg(long)]
    pub group: Option<String>,
}

#[derive(Debug, Clone, Subcommand)]
pub enum ArrivalsAction {
    /// The emails behind one count, newest first: exactly as many as the
    /// count. Defaults to the line's window.
    List {
        /// messages, todo, updates, reading, archive, screened_out, spam or
        /// sorting. Omitted: every arrival.
        #[arg(long)]
        mode: Option<String>,
        /// RFC 3339; the default is the line's window.
        #[arg(long)]
        since: Option<String>,
        #[arg(long)]
        until: Option<String>,
        #[arg(long, default_value_t = 100)]
        limit: u32,
    },
}

#[derive(Debug, Clone, Subcommand)]
pub enum CorrectionsAction {
    /// Put a move back exactly as it was. Undoing twice changes nothing.
    Undo { id: i64 },
}

#[derive(Debug, Clone, Subcommand)]
pub enum RecordsAction {
    /// The ledger (the default): records by month, newest first.
    List {
        #[command(flatten)]
        filter: RecordFilterArgs,
        #[arg(long, default_value_t = 200)]
        limit: u32,
        #[arg(long, default_value_t = 0)]
        offset: u32,
    },
    /// Subscriptions: receipts and invoices that come every week, month,
    /// quarter or year, with the next charge, the yearly cost, price
    /// changes and status (active, overdue, ended), and totals per
    /// currency. `--format json` for scripts and agents.
    Subscriptions,
    /// One record with every field and where it came from.
    Show { record_id: String },
    /// Ask for a field: "lisbon booking ref", "dell receipt 2025". A query
    /// that only names something ("anthropic") lists every match. Falls back
    /// to `mxr ask` over all mail only when no record matches.
    #[command(visible_alias = "find")]
    Ask {
        query: String,
        /// Don't fall back to `mxr ask` when no record matches.
        #[arg(long)]
        no_fallback: bool,
        /// List every match, even when one answers the query.
        #[arg(long)]
        all: bool,
        /// Records in a list's page.
        #[arg(long, default_value_t = 200)]
        limit: u32,
        /// Where a list's page starts.
        #[arg(long, default_value_t = 0)]
        offset: u32,
    },
    /// Fix a field (field=value), confirm one (--confirm), confirm the
    /// whole card (--confirm-all) or go back to the extracted value
    /// (--clear). Your value wins on every re-run.
    Fix {
        record_id: String,
        #[arg(value_name = "FIELD=VALUE", conflicts_with_all = ["confirm", "confirm_all", "clear"])]
        edit: Option<String>,
        #[arg(long, value_name = "FIELD")]
        confirm: Option<String>,
        #[arg(long)]
        confirm_all: bool,
        #[arg(long, value_name = "FIELD")]
        clear: Option<String>,
        /// With issuer=NAME: name this sender's issuer on every record, now
        /// and later.
        #[arg(long)]
        sender: bool,
        #[arg(long)]
        dry_run: bool,
    },
    /// Not a record: take these out of Records. The emails are untouched
    /// and they are never filed again.
    Dismiss {
        #[arg(value_name = "RECORD_ID", required = true)]
        record_ids: Vec<String>,
        /// Bring dismissed records back.
        #[arg(long)]
        restore: bool,
        #[arg(long)]
        dry_run: bool,
    },
    /// File an email as a record yourself.
    File {
        message_id: String,
        /// receipt, order, booking, invoice, statement, ticket, contract,
        /// warranty or account; the detector's reading otherwise.
        #[arg(long)]
        kind: Option<String>,
        #[arg(long)]
        dry_run: bool,
    },
    /// Always or never file mail from this email's sender.
    Sender {
        message_id: String,
        #[arg(long, conflicts_with_all = ["never", "clear"])]
        always: bool,
        #[arg(long, conflicts_with = "clear")]
        never: bool,
        /// Let the rules decide again.
        #[arg(long)]
        clear: bool,
        /// The kind "always" files as.
        #[arg(long)]
        kind: Option<String>,
        #[arg(long)]
        dry_run: bool,
    },
    /// Export records as CSV: --dry-run shows the row count, totals,
    /// unchecked rows and missing PDFs first.
    Export {
        /// CSV is the export format; the flag is accepted for scripts.
        #[arg(long)]
        csv: bool,
        #[command(flatten)]
        filter: RecordFilterArgs,
        /// Write the CSV here instead of standard output.
        #[arg(long, value_name = "FILE")]
        out: Option<std::path::PathBuf>,
        /// Copy each record's PDF into this folder.
        #[arg(long, value_name = "DIR")]
        pdfs: Option<std::path::PathBuf>,
        #[arg(long)]
        dry_run: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum TodoStateArg {
    Open,
    Done,
    Dismissed,
    Expired,
}

#[derive(Debug, Clone, Subcommand)]
pub enum DeliveriesAction {
    /// List tracked deliveries (default).
    List {
        /// Which set: active (default), delivered, all, dismissed.
        #[arg(long, default_value = "active")]
        filter: String,
    },
    /// Show one delivery, including its source messages.
    Get { delivery_id: String },
    /// Mark a delivery delivered/done (leaves the active list).
    Resolve { delivery_id: String },
    /// Hide a delivery (false positive).
    Dismiss { delivery_id: String },
    /// Take back the last dismiss or resolve: the delivery returns as it was.
    Reopen { delivery_id: String },
    /// Re-scan recent mail for deliveries.
    Scan {
        /// Window in days to scan (default 90).
        #[arg(long)]
        since_days: Option<u32>,
        /// Preview detections without writing or calling the LLM.
        #[arg(long)]
        dry_run: bool,
    },
}

#[derive(Debug, Clone, Subcommand)]
pub enum SignaturesAction {
    /// List all signatures (default if no subcommand)
    List,
    /// Create or update a signature inline
    Set {
        /// Human-readable signature name
        name: String,
        /// Signature body. The RFC 3676 `-- ` delimiter is inserted at compose time if absent.
        body: String,
    },
    /// Delete a signature by name
    Remove { name: String },
    /// List scoped default signatures
    Defaults,
    /// Set a scoped default signature
    Default {
        /// Signature name
        name: String,
        /// Which compose kind this default applies to
        #[arg(long, value_enum, default_value = "all")]
        kind: SignatureDefaultKindArg,
        /// Account selector (key, name, email, or id). Omit for global default.
        #[arg(long)]
        account: Option<String>,
        /// Exact from-address default within the account.
        #[arg(long = "from", requires = "account")]
        from_email: Option<String>,
    },
    /// Clear a scoped default signature
    ClearDefault {
        /// Which compose kind to clear
        #[arg(long, value_enum, default_value = "all")]
        kind: SignatureDefaultKindArg,
        /// Account selector (key, name, email, or id). Omit for global default.
        #[arg(long)]
        account: Option<String>,
        /// Exact from-address default within the account.
        #[arg(long = "from", requires = "account")]
        from_email: Option<String>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum SignatureDefaultKindArg {
    All,
    New,
    Reply,
}

#[derive(Debug, Clone, Subcommand)]
pub enum DeskAction {
    /// Done waiting: take conversations you wrote last off Waiting on until
    /// a new message arrives in them.
    Dismiss {
        /// Thread ids, as `mxr desk --format ids` prints them.
        #[arg(required = true)]
        thread_ids: Vec<String>,
        /// Show which conversations would be dismissed without changing anything.
        #[arg(long)]
        dry_run: bool,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
    /// Undo a dismissal: the conversations wait again.
    Restore {
        #[arg(required = true)]
        thread_ids: Vec<String>,
    },
    /// Done: nothing for you to do here, put it away.
    ///
    /// You owe and New from people are archived, marked read and stay off
    /// the desk until someone writes in the conversation again. Waiting on
    /// is marked read and done waiting. A Due promise is resolved and its
    /// conversation marked read. Prints an undo id for `mxr undo`.
    Done {
        /// Thread ids, as `mxr desk --format ids` prints them.
        #[arg(required = true)]
        thread_ids: Vec<String>,
        /// The lane the conversations are in. Default: waiting when you
        /// wrote last, otherwise owed.
        #[arg(long, value_enum)]
        lane: Option<DeskLaneArg>,
        /// Resolve this promise (a Due row's commitment id). Takes one
        /// thread id.
        #[arg(long, value_name = "COMMITMENT_ID")]
        promise: Option<String>,
        /// Show what Done would change without changing anything.
        #[arg(long)]
        dry_run: bool,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
    /// Reply later, or wait for a reply, until a time.
    ///
    /// When they wrote last: reply later. The conversation leaves the desk
    /// and the reply queue and comes back to both at the time. When you
    /// wrote last: it leaves Waiting on and comes back at the time if
    /// nobody has replied, joining the reply queue. Prints an undo id for
    /// `mxr undo`.
    Later {
        /// Thread ids, as `mxr desk --format ids` prints them.
        #[arg(required = true)]
        thread_ids: Vec<String>,
        /// When it comes back, in local time: `tue 9`, `tomorrow`,
        /// `in 3d`, `next week`, or RFC3339. Preview with `mxr time`.
        #[arg(long)]
        at: String,
        /// Show what would be set without changing anything.
        #[arg(long)]
        dry_run: bool,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum DeskLaneArg {
    Owed,
    Due,
    Waiting,
    PeopleNew,
}

#[derive(Debug, Clone, Subcommand)]
pub enum CommitmentsAction {
    /// Mark a commitment resolved by id.
    Resolve { id: String },
    /// Keep a promise from a message you sent, due at a time, so it comes
    /// back when due. Adding it again moves the date.
    Add {
        /// The sent message the promise is in.
        message_id: String,
        /// What you promised, such as "send the deck".
        #[arg(long)]
        what: String,
        /// When it is due: "fri", "tomorrow 9am", "in 3d" or RFC3339.
        #[arg(long)]
        due: String,
        /// Show what would be kept without storing it.
        #[arg(long)]
        dry_run: bool,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
    /// Find promises you made in a message you sent, with their due times.
    Detect {
        /// The sent message to read.
        message_id: String,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
}

#[derive(Debug, Clone, Subcommand)]
pub enum VoiceAction {
    /// Show the profile (default if omitted).
    Show,
    /// Rebuild the profile from outbound mail.
    Rebuild,
}

#[derive(Debug, Clone, Subcommand)]
pub enum HumanizeAction {
    /// Score arbitrary text.
    Score { text: String },
    /// Rewrite arbitrary text using the LLM rewrite pass.
    Rewrite {
        text: String,
        #[arg(long = "max-iterations")]
        max_iterations: Option<u8>,
    },
}

#[derive(Debug, Clone, Subcommand)]
pub enum ReadingAction {
    /// The edition (the default): since your last visit, earlier this week
    /// and fading, with the Later shelf's count.
    Edition {
        /// Look without counting it as a visit, so "since you were last
        /// here" doesn't move on.
        #[arg(long)]
        peek: bool,
    },
    /// The Later shelf, or put items on it and take them off. Later never
    /// fades.
    Later {
        /// Items to put on Later.
        #[arg(long = "add", value_name = "ITEM")]
        add: Vec<String>,
        /// Items to take off Later.
        #[arg(long = "remove", value_name = "ITEM", conflicts_with = "add")]
        remove: Vec<String>,
        #[arg(long)]
        dry_run: bool,
    },
    /// Read one item: the issue as reader text, or with --article the
    /// article it links to. --article contacts the article's site (named
    /// first) unless a copy is saved.
    Open {
        item: String,
        #[arg(long)]
        article: bool,
        /// Fetch the article again even when a copy is saved.
        #[arg(long, requires = "article")]
        refresh: bool,
    },
    /// Let go of items in Newsletters, or of everything in the edition with
    /// --all. Preview with --dry-run; `mxr undo` reverses it.
    LetGo {
        #[arg(value_name = "ITEM")]
        items: Vec<String>,
        #[arg(long, conflicts_with = "items")]
        all: bool,
        #[arg(long)]
        dry_run: bool,
    },
    /// Save a passage from an item as a highlight.
    Highlight {
        item: String,
        quote: String,
        #[arg(long)]
        note: Option<String>,
        /// Taken from the fetched article rather than the issue.
        #[arg(long)]
        article: bool,
        /// The paragraph (counting from 0) the passage is in, so the
        /// highlight marks that one and not the first match.
        #[arg(long)]
        paragraph: Option<u32>,
    },
    /// Change the note on a highlight you made, by its id (shown by
    /// `newsletters open` and in `newsletters export --format json`). A blank TEXT
    /// clears the note. Preview with --dry-run; `mxr undo` restores the old
    /// note. Highlights made in Marginalia are changed there.
    Note {
        highlight: String,
        text: String,
        #[arg(long)]
        dry_run: bool,
    },
    /// Remove a highlight you made, by its id. Preview with --dry-run;
    /// `mxr undo` puts it back. Highlights made in Marginalia are removed
    /// there.
    Unhighlight {
        highlight: String,
        #[arg(long)]
        dry_run: bool,
    },
    /// Every highlight as Markdown (the default) or JSON.
    Export {
        /// Markdown, ready for a notes app (the default).
        #[arg(long)]
        markdown: bool,
    },
    /// Every source in Newsletters, best read first, with its fade window and
    /// the evidence for unsubscribing.
    Sources,
    /// Marginalia, a reading app: send an item there to read it with
    /// Marginalia's tools, and read the highlights made there back.
    Marginalia {
        #[command(subcommand)]
        action: MarginaliaAction,
    },
    /// Newsletters' inbox mail grouped by sender, as before the edition.
    Senders {
        /// Only this sender's bundle.
        #[arg(long)]
        sender: Option<String>,
        /// Bundles to show.
        #[arg(long, default_value_t = 50)]
        limit: u32,
        /// Bundles to skip, for paging.
        #[arg(long, default_value_t = 0)]
        offset: u32,
        /// Messages listed per bundle; counts always cover the whole bundle.
        #[arg(long, default_value_t = 3)]
        messages: u32,
    },
}

#[derive(Debug, Clone, Subcommand)]
pub enum MarginaliaAction {
    /// Whether Marginalia is connected, where, and how many items were sent.
    Status,
    /// Connect Marginalia: its address, and a personal token from its
    /// Account page, Connected apps. The token is read from standard input
    /// (or asked for), checked with Marginalia, then kept in the secrets
    /// file.
    Connect {
        /// Marginalia's address, such as `https://reader.example.com`.
        #[arg(long)]
        url: String,
    },
    /// Forget Marginalia and remove its token. What was sent stays there.
    Disconnect,
    /// Send an item to Marginalia, or find it there if it was sent before.
    /// A digest link's article is fetched first when it isn't saved.
    /// --dry-run names what would be sent and where, and contacts nothing.
    Send {
        item: String,
        #[arg(long)]
        dry_run: bool,
        /// Open it in Marginalia afterwards.
        #[arg(long, conflicts_with = "dry_run")]
        open: bool,
    },
    /// Read back the highlights made in Marginalia, on one item or on
    /// every item sent there. Highlights made in mxr are never changed.
    Sync { item: Option<String> },
}

/// `--all` and what goes with it, shared by the commands that can act on every
/// match of a `--search`: `archive`, `read-archive`, `label` and `unlabel`.
#[derive(Debug, Clone, Default, clap::Args)]
pub struct BulkAllArgs {
    /// Act on every message the search matches, not only the newest 1,000.
    /// The daemon resolves the whole set, so the exact count is shown before
    /// anything changes, and runs it as one background job that this command
    /// waits for. An --all job cannot be undone: preview it with --dry-run
    /// first, since the preview is the check.
    #[arg(
        long,
        requires = "search",
        conflicts_with_all = ["message_ids", "async_job"]
    )]
    pub all: bool,
    /// With --all, return once the daemon has accepted the job instead of
    /// waiting for it. Follow it with `mxr jobs <JOB_ID>`.
    #[arg(long, requires = "all")]
    pub no_wait: bool,
    /// With --all, run exactly the messages an earlier `--all --dry-run`
    /// counted (its `preview_token`; valid for 10 minutes, once).
    #[arg(
        long,
        requires = "all",
        conflicts_with = "dry_run",
        value_name = "TOKEN"
    )]
    pub preview_token: Option<String>,
}

/// Listing options of `mxr paper-trail`.
#[derive(Debug, Clone, clap::Args)]
pub struct PlaceArgs {
    /// Limit to one account; the default covers every account.
    #[arg(long)]
    pub account: Option<String>,
    /// Only this sender's bundle.
    #[arg(long)]
    pub sender: Option<String>,
    /// Bundles to show.
    #[arg(long, default_value_t = 50)]
    pub limit: u32,
    /// Bundles to skip, for paging.
    #[arg(long, default_value_t = 0)]
    pub offset: u32,
    /// Messages listed per bundle; counts always cover the whole bundle.
    #[arg(long, default_value_t = 3)]
    pub messages: u32,
    #[arg(long)]
    pub format: Option<OutputFormat>,
}

/// A place for mail that isn't from people.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum PlaceArg {
    #[value(name = "newsletters", alias = "reading")]
    Reading,
    #[value(name = "notices", aliases = ["paper-trail", "updates"])]
    PaperTrail,
}

/// Where a sender's mail goes. `auto` returns it to the automatic rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum SenderKindArg {
    People,
    #[value(name = "newsletters", alias = "reading")]
    Reading,
    #[value(name = "notices", aliases = ["paper-trail", "updates"])]
    PaperTrail,
    ScreenedOut,
    Auto,
}

#[derive(Debug, Clone, Subcommand)]
pub enum SenderAction {
    /// Move a sender to people, Newsletters, Notices or screened out, for
    /// their mail now and later; `auto` hands it back to the automatic
    /// rules.
    Kind {
        email: String,
        kind: SenderKindArg,
        /// The account the sender writes to; defaults to the only or
        /// default account.
        #[arg(long)]
        account: Option<String>,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum CommitmentStatusArg {
    Open,
    Resolved,
    Expired,
}

#[derive(Debug, Clone, Subcommand)]
pub enum RepliesAction {
    /// List messages flagged for reply-later (default if no subcommand given)
    List,
    /// Walk the reply-later queue interactively
    Walk,
    /// Mark a message for reply-later
    Add { message_id: String },
    /// Clear the reply-later flag on a message
    Remove { message_id: String },
}

#[derive(Debug, Clone, PartialEq, Eq, ValueEnum)]
pub enum BodyViewArg {
    Reader,
    Raw,
    Html,
    Headers,
}

#[derive(Debug, Clone, PartialEq, Eq, ValueEnum)]
pub enum OutputFormat {
    Table,
    Json,
    Jsonl,
    Csv,
    Ids,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum TriageSortArg {
    Date,
    Verdict,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum TriageVerdictArg {
    Action,
    Fyi,
    Routine,
}

#[derive(Subcommand)]
pub enum InviteAction {
    /// Show the calendar invite attached to one message
    Show {
        message_id: String,
        #[arg(long)]
        account: Option<String>,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
    /// Reply to a calendar invite
    Reply {
        message_id: String,
        #[arg(long)]
        account: Option<String>,
        #[arg(value_enum)]
        action: InviteReplyActionArg,
        #[arg(long)]
        dry_run: bool,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
}

#[derive(Subcommand)]
pub enum InvitesAction {
    /// List recent calendar invites
    List {
        #[arg(long, default_value_t = 50)]
        limit: u32,
        #[arg(long)]
        account: Option<String>,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
    /// Backfill invite rows from already stored message bodies
    Backfill {
        #[arg(long)]
        account: Option<String>,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
    /// List unified detected calendar events across all sources
    Events {
        #[arg(long, default_value_t = 50)]
        limit: u32,
        #[arg(long)]
        since_utc: Option<i64>,
        #[arg(long)]
        account: Option<String>,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
    /// Export an RFC 5545 .ics calendar payload for a message event
    Ics {
        message_id: String,
        #[arg(long)]
        out: Option<std::path::PathBuf>,
        #[arg(long)]
        account: Option<String>,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
    /// Opt-in CalDAV calendar write-back (status, connect, disconnect, push, delete)
    Caldav {
        #[command(subcommand)]
        action: CalDavAction,
    },
}

#[derive(Subcommand)]
pub enum CalDavAction {
    /// Show whether opt-in CalDAV calendar write-back is connected
    Status {
        #[arg(long)]
        format: Option<OutputFormat>,
    },
    /// List events from the connected CalDAV calendar
    Events {
        /// Window start as Unix epoch seconds (defaults to 60 days ago)
        #[arg(long)]
        start_utc: Option<i64>,
        /// Window end as Unix epoch seconds (defaults to 180 days ahead)
        #[arg(long)]
        end_utc: Option<i64>,
        /// Maximum number of events to return
        #[arg(long, default_value_t = 200)]
        limit: u32,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
    /// Connect a CalDAV calendar collection URL (prompts for password or reads stdin)
    Connect {
        #[arg(long)]
        url: String,
        #[arg(long)]
        username: String,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
    /// Disconnect CalDAV write-back and remove the stored password
    Disconnect {
        #[arg(long)]
        format: Option<OutputFormat>,
    },
    /// Push a detected calendar event to the configured CalDAV calendar
    Push {
        message_id: String,
        #[arg(long)]
        dry_run: bool,
        #[arg(long)]
        force: bool,
        #[arg(long)]
        account: Option<String>,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
    /// Delete a previously pushed calendar event from the configured CalDAV calendar
    Delete {
        message_id: String,
        #[arg(long)]
        dry_run: bool,
        #[arg(long)]
        force: bool,
        #[arg(long)]
        account: Option<String>,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum InviteReplyActionArg {
    Accept,
    Tentative,
    Decline,
}

impl From<InviteReplyActionArg> for mxr_protocol::CalendarInviteActionData {
    fn from(value: InviteReplyActionArg) -> Self {
        match value {
            InviteReplyActionArg::Accept => Self::Accept,
            InviteReplyActionArg::Tentative => Self::Tentative,
            InviteReplyActionArg::Decline => Self::Decline,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, ValueEnum)]
pub enum ActivityTierArg {
    Ephemeral,
    Standard,
    Important,
}

#[derive(Debug, Clone, PartialEq, Eq, ValueEnum)]
pub enum ActivitySourceArg {
    Human,
    Tui,
    Cli,
    Script,
    Web,
    Daemon,
    Agent,
    Mcp,
    Assistant,
}

#[derive(Debug, Clone, PartialEq, Eq, ValueEnum)]
pub enum ActivityGroupByArg {
    Action,
    Day,
    Source,
    TargetKind,
    Hour,
}

#[derive(Debug, Clone, PartialEq, Eq, ValueEnum)]
pub enum ActivityExportFormatArg {
    Csv,
    Json,
    Ndjson,
}

#[derive(Debug, Clone, PartialEq, Eq, ValueEnum)]
pub enum ActivityClearWindow {
    #[value(name = "1h")]
    LastHour,
    #[value(name = "1d")]
    LastDay,
    #[value(name = "7d")]
    LastWeek,
    #[value(name = "30d")]
    LastMonth,
    All,
}

/// Shared filter args for activity read/redact subcommands.
#[derive(Debug, Clone, clap::Args)]
pub struct ActivityFilterArgs {
    /// Relative duration (e.g. `1h`, `3d`, `2w`) or ISO date inclusive lower bound.
    #[arg(long)]
    pub since: Option<String>,
    /// Relative duration or ISO date exclusive upper bound. Defaults to now.
    #[arg(long)]
    pub until: Option<String>,
    /// Originating client. Repeatable.
    #[arg(long, value_enum)]
    pub source: Vec<ActivitySourceArg>,
    /// Exact action token (e.g. `mail.archive`). Repeatable.
    #[arg(long)]
    pub action: Vec<String>,
    /// Match all actions starting with this prefix (e.g. `mail.`).
    #[arg(long)]
    pub prefix: Option<String>,
    /// Filter by target kind (`thread`, `message`, `draft`, `search`, ...).
    #[arg(long)]
    pub target_kind: Option<String>,
    /// Filter by exact target id.
    #[arg(long)]
    pub target_id: Option<String>,
    /// Retention tier. Repeatable.
    #[arg(long, value_enum)]
    pub tier: Vec<ActivityTierArg>,
    /// Filter by account id.
    #[arg(long)]
    pub account: Option<String>,
    /// FTS5 expression against context_json.
    #[arg(long)]
    pub query: Option<String>,
    /// Include tombstoned rows in the result.
    #[arg(long)]
    pub include_redacted: bool,
}

#[derive(Debug, Clone, Subcommand)]
pub enum ActivityAction {
    /// List recent activity in reverse chronological order.
    List {
        #[command(flatten)]
        filter: ActivityFilterArgs,
        /// Page size. Capped server-side to 500.
        #[arg(long, default_value_t = 50)]
        limit: u32,
        /// Resume from a previous cursor: `--cursor TS,ID`.
        #[arg(long)]
        cursor: Option<String>,
        #[arg(long, value_enum)]
        format: Option<OutputFormat>,
    },
    /// Group and count activity rows over a time window.
    Stats {
        #[command(flatten)]
        filter: ActivityFilterArgs,
        #[arg(long, value_enum, default_value_t = ActivityGroupByArg::Action)]
        group_by: ActivityGroupByArg,
        #[arg(long, value_enum)]
        format: Option<OutputFormat>,
    },
    /// Most-frequent actions in a window. Convenience over `stats --group-by action`.
    Top {
        #[command(flatten)]
        filter: ActivityFilterArgs,
        #[arg(long, default_value_t = 20)]
        limit: u32,
        #[arg(long, value_enum)]
        format: Option<OutputFormat>,
    },
    /// Export matching rows in CSV / JSON / NDJSON.
    Export {
        #[command(flatten)]
        filter: ActivityFilterArgs,
        #[arg(long, value_enum)]
        format: ActivityExportFormatArg,
        /// Write to this path instead of stdout.
        #[arg(long)]
        out: Option<String>,
    },
    /// Hard-delete rows older than `--before`. Destructive; confirms unless `--yes`.
    Prune {
        /// Relative duration (e.g. `90d`) or ISO date. Required.
        #[arg(long)]
        before: String,
        #[arg(long, value_enum)]
        tier: Option<ActivityTierArg>,
        #[arg(long)]
        dry_run: bool,
        #[arg(long)]
        yes: bool,
    },
    /// Tombstone rows by id or filter. Destructive; confirms unless `--yes`.
    Redact {
        /// Comma-separated row ids.
        #[arg(long, num_args = 1.., value_delimiter = ',')]
        ids: Vec<i64>,
        #[command(flatten)]
        filter: ActivityFilterArgs,
        #[arg(long)]
        dry_run: bool,
        #[arg(long)]
        yes: bool,
    },
    /// Convenience tombstone over a recent time window. Browser-history style.
    Clear {
        #[arg(long = "last", value_enum)]
        window: ActivityClearWindow,
        /// Also tombstone important-tier rows (sends, redactions, etc.).
        #[arg(long)]
        include_important: bool,
        #[arg(long)]
        dry_run: bool,
        #[arg(long)]
        yes: bool,
    },
    /// Pause recording. With `--for DURATION`, auto-resumes after.
    Pause {
        #[arg(long = "for")]
        for_: Option<String>,
        #[arg(long)]
        quiet: bool,
    },
    /// Resume recording.
    Resume,
    /// Show current recorder status (paused state, retention defaults).
    Status {
        #[arg(long, value_enum)]
        format: Option<OutputFormat>,
    },
    /// Manage saved filter presets. Slug-keyed, like saved searches.
    Saved {
        #[command(subcommand)]
        action: ActivitySavedAction,
    },
    /// Follow new activity. Press Ctrl-C to stop.
    Tail {
        #[command(flatten)]
        filter: ActivityFilterArgs,
        /// Initial backfill — show this many recent rows before tailing.
        #[arg(short = 'n', long, default_value_t = 20)]
        lines: u32,
        /// Poll interval in seconds.
        #[arg(long, default_value_t = 2)]
        interval: u64,
        #[arg(long, value_enum)]
        format: Option<OutputFormat>,
    },
    /// Resolve a fuzzy time phrase ("yesterday afternoon", "last hour") and
    /// list activity from that window.
    Recall {
        /// Time phrase to resolve.
        phrase: String,
        #[arg(long, default_value_t = 50)]
        limit: u32,
        #[arg(long, value_enum)]
        format: Option<OutputFormat>,
    },
    /// Print a prose narrative of what you did in the window.
    Replay {
        #[arg(long, default_value = "1h")]
        since: String,
        #[arg(long, default_value_t = 200)]
        limit: u32,
        #[arg(long, value_enum)]
        format: Option<OutputFormat>,
    },
}

#[derive(Debug, Clone, Subcommand)]
#[expect(
    clippy::large_enum_variant,
    reason = "clap keeps subcommand argument fields inline to preserve the CLI parser shape"
)]
pub enum ActivitySavedAction {
    /// List all saved filter presets.
    List {
        #[arg(long, value_enum)]
        format: Option<OutputFormat>,
    },
    /// Save the current filter under a slug.
    Save {
        slug: String,
        #[arg(long)]
        name: String,
        #[command(flatten)]
        filter: ActivityFilterArgs,
    },
    /// Delete a preset by slug.
    Delete { slug: String },
    /// Apply a preset and list the matching rows.
    Open {
        slug: String,
        #[arg(long, default_value_t = 50)]
        limit: u32,
        #[arg(long, value_enum)]
        format: Option<OutputFormat>,
    },
}

#[derive(Debug, Clone, Subcommand)]
pub enum DecisionsAction {
    /// Re-extract decisions from every thread within --since N days.
    /// Idempotent on unchanged thread content.
    Rebuild {
        #[arg(long)]
        account: Option<String>,
        #[arg(long = "since", default_value_t = 180)]
        since_days: u32,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
    /// Show a single decision row by its id (returned by `mxr decisions
    /// --format json|ids`). Exits non-zero when the id is unknown so
    /// scripts can branch on presence.
    Show {
        id: String,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
}

#[derive(Debug, Clone, Subcommand)]
pub enum RelationshipsAction {
    /// Rebuild the profile and summary of every contact with mail in the
    /// last --since days, backfilled mail included.
    ///
    /// Background AI summarises a contact only once mail with them arrives
    /// live, never from the mail the first sync downloaded. This sends the
    /// older contacts' mail to your model, one call per contact whose
    /// summary is missing or stale. Run --dry-run first to see how many.
    Rebuild {
        #[arg(long)]
        account: Option<String>,
        /// Window in days: contacts with mail in it are rebuilt.
        #[arg(long = "since", default_value_t = 30)]
        since_days: u32,
        /// Count the contacts and model calls without writing or calling
        /// the model.
        #[arg(long)]
        dry_run: bool,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
}

#[derive(Debug, Clone, Subcommand)]
pub enum BriefingAction {
    /// What matters before reading a conversation: the person, whether you
    /// owe a reply, open promises, and the gist and ask from a model.
    ///
    /// Facts come from the local store. The gist and ask need a configured
    /// model; `--no-ai` skips them.
    Context {
        thread_id: String,
        /// Facts from the local store only; don't ask the model.
        #[arg(long)]
        no_ai: bool,
        /// Ask the model again instead of using the cached gist.
        #[arg(long, conflicts_with = "no_ai")]
        refresh: bool,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
    Thread {
        thread_id: String,
        #[arg(long)]
        refresh: bool,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
    /// One line per conversation: what it is about and what it asks of
    /// you, the gist the desk and inbox rows show.
    ///
    /// Answers from the cache at once. With `--generate`, conversations
    /// from people that have no gist yet are queued for the model in the
    /// order given; `mxr events --type gist` shows each as it lands. With
    /// `--automated`, receipts, alerts and other automated mail (what
    /// Notices shows) are queued too, each written as the one fact it
    /// reports.
    Gists {
        #[arg(required = true, num_args = 1..=100)]
        thread_ids: Vec<String>,
        /// Queue the missing gists for the model.
        #[arg(long)]
        generate: bool,
        /// With `--generate`, also queue automated senders' mail.
        #[arg(long, requires = "generate")]
        automated: bool,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
    Recipient {
        email: String,
        #[arg(long)]
        account: Option<String>,
        #[arg(long)]
        refresh: bool,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
}

#[derive(Debug, Clone, Subcommand)]
pub enum CadenceAction {
    /// Add a contact to the watchlist.
    Watch {
        email: String,
        #[arg(long)]
        account: Option<String>,
        #[arg(long = "expected-days")]
        expected_days: Option<f64>,
        /// Expected cadence as a duration, e.g. `14d`, `2w`, or `30 days`.
        #[arg(long = "every")]
        every: Option<String>,
        #[arg(long)]
        note: Option<String>,
        /// Watch the contact even if it looks like a list sender.
        #[arg(long)]
        allow_list_sender: bool,
    },
    /// Remove a contact from the watchlist.
    Unwatch {
        email: String,
        #[arg(long)]
        account: Option<String>,
    },
    /// List currently watched contacts.
    List {
        #[arg(long)]
        account: Option<String>,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
    /// List watched contacts whose interval has drifted past expected.
    Drift {
        #[arg(long)]
        account: Option<String>,
        #[arg(long)]
        format: Option<OutputFormat>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum ArchiveAskModeArg {
    Hybrid,
    Lexical,
    Semantic,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
#[clap(rename_all = "lowercase")]
pub enum StorageGroupByArg {
    Sender,
    Mimetype,
    Label,
    /// Per-message ranking: returns the single biggest emails with their
    /// IDs, so the output can drive `mxr search`/`mxr trash`/etc directly.
    Message,
}

impl StorageGroupByArg {
    pub fn as_core(self) -> Option<mxr_core::types::StorageGroupBy> {
        match self {
            Self::Sender => Some(mxr_core::types::StorageGroupBy::Sender),
            Self::Mimetype => Some(mxr_core::types::StorageGroupBy::Mimetype),
            Self::Label => Some(mxr_core::types::StorageGroupBy::Label),
            Self::Message => None,
        }
    }
}

pub fn unsupported_command_guidance(args: &[String]) -> Option<String> {
    let command = args.get(1)?.as_str();
    match command {
        "start" => Some(
            "Unknown subcommand `start`. Use `mxr daemon` to start the daemon, `mxr daemon --foreground` to debug it, or `mxr status` to inspect it.".to_string(),
        ),
        "stop" => Some(format!(
            "Unknown subcommand `{command}`. Use `mxr status`, `mxr logs --level error`, or run `mxr daemon --foreground` in a terminal for diagnosis."
        )),
        "daemon" => match args.get(2).map(String::as_str) {
            Some("start") => Some(
                "`mxr daemon` starts the daemon directly. Use `mxr daemon` or `mxr daemon --foreground`.".to_string(),
            ),
            Some("status") => Some(
                "`mxr daemon` has no `status` verb. Use `mxr status`.".to_string(),
            ),
            Some("logs") => Some(
                "`mxr daemon` has no `logs` verb. Use `mxr logs`.".to_string(),
            ),
            Some("restart") => Some(
                "`mxr daemon` has no restart verb. Use `mxr restart`.".to_string(),
            ),
            _ => None,
        },
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recovery_mutations_require_the_previewed_workspace_and_revision() {
        let owner = r#"{"workspace_id":"workspace-a","recovery_generation":"generation-a"}"#;
        assert!(Cli::try_parse_from(["mxr", "recovery", "activate", "--confirm"]).is_err());
        let activate = Cli::try_parse_from([
            "mxr",
            "recovery",
            "activate",
            "--expected-workspace",
            owner,
            "--source-owner-stopped",
            "--confirm",
        ])
        .expect("activation uses the explicitly reviewed owner");
        assert!(matches!(
            activate.command,
            Some(Command::Recovery {
                action: RecoveryAction::Activate {
                    expected_workspace,
                    source_owner_stopped: true,
                    confirm: true,
                    ..
                }
            }) if expected_workspace == owner
        ));

        assert!(Cli::try_parse_from([
            "mxr",
            "recovery",
            "prepare-draft",
            "draft-a",
            "--expected-revision",
            "4",
        ])
        .is_err());
        let prepare = Cli::try_parse_from([
            "mxr",
            "recovery",
            "prepare-draft",
            "draft-a",
            "--expected-revision",
            "4",
            "--expected-workspace",
            owner,
            "--confirm",
        ])
        .expect("preparation carries the previewed owner and revision");
        assert!(matches!(
            prepare.command,
            Some(Command::Recovery {
                action: RecoveryAction::PrepareDraft {
                    expected_workspace,
                    expected_revision: 4,
                    confirm: true,
                    ..
                }
            }) if expected_workspace == owner
        ));
    }

    #[test]
    fn unsubscribe_search_cannot_combine_with_purge() {
        assert!(Cli::try_parse_from([
            "mxr",
            "unsubscribe",
            "news@example.com",
            "--search",
            "label:promos",
            "--purge",
            "--yes",
        ])
        .is_err());
    }

    #[test]
    fn message_mutations_accept_dry_run_format_and_stdin_mode() {
        let cases: &[&[&str]] = &[
            &["mxr", "archive", "--dry-run", "--format", "json"],
            &["mxr", "read-archive", "--dry-run", "--format", "json"],
            &["mxr", "trash", "--dry-run", "--format", "json"],
            &["mxr", "spam", "--dry-run", "--format", "json"],
            &["mxr", "star", "--dry-run", "--format", "json"],
            &["mxr", "unstar", "--dry-run", "--format", "json"],
            &["mxr", "read", "--dry-run", "--format", "json"],
            &["mxr", "unread", "--dry-run", "--format", "json"],
            &["mxr", "label", "FollowUp", "--dry-run", "--format", "json"],
            &[
                "mxr",
                "unlabel",
                "FollowUp",
                "--dry-run",
                "--format",
                "json",
            ],
            &["mxr", "move", "Done", "--dry-run", "--format", "json"],
            &[
                "mxr",
                "route",
                "--to",
                "Follow Up",
                "--from-queue",
                "Notto",
                "--archive",
                "--dry-run",
                "--format",
                "json",
            ],
            &[
                "mxr",
                "snooze",
                "--until",
                "tomorrow",
                "--dry-run",
                "--format",
                "json",
            ],
            &["mxr", "unsnooze", "--dry-run", "--format", "json"],
            &["mxr", "unsubscribe", "--dry-run", "--format", "json"],
        ];

        for args in cases {
            let cli = Cli::try_parse_from(*args)
                .unwrap_or_else(|error| panic!("{args:?} should parse: {error}"));
            match cli.command {
                Some(
                    Command::Archive {
                        message_ids,
                        dry_run,
                        format,
                        ..
                    }
                    | Command::ReadArchive {
                        message_ids,
                        dry_run,
                        format,
                        ..
                    }
                    | Command::Trash {
                        message_ids,
                        dry_run,
                        format,
                        ..
                    }
                    | Command::Spam {
                        message_ids,
                        dry_run,
                        format,
                        ..
                    }
                    | Command::Star {
                        message_ids,
                        dry_run,
                        format,
                        ..
                    }
                    | Command::Unstar {
                        message_ids,
                        dry_run,
                        format,
                        ..
                    }
                    | Command::MarkRead {
                        message_ids,
                        dry_run,
                        format,
                        ..
                    }
                    | Command::Unread {
                        message_ids,
                        dry_run,
                        format,
                        ..
                    }
                    | Command::Label {
                        message_ids,
                        dry_run,
                        format,
                        ..
                    }
                    | Command::Unlabel {
                        message_ids,
                        dry_run,
                        format,
                        ..
                    }
                    | Command::MoveMsg {
                        message_ids,
                        dry_run,
                        format,
                        ..
                    }
                    | Command::Route {
                        message_ids,
                        dry_run,
                        format,
                        ..
                    }
                    | Command::Snooze {
                        message_ids,
                        dry_run,
                        format,
                        ..
                    }
                    | Command::Unsnooze {
                        message_ids,
                        dry_run,
                        format,
                        ..
                    }
                    | Command::Unsubscribe {
                        message_ids,
                        dry_run,
                        format,
                        ..
                    },
                ) => {
                    assert!(message_ids.is_empty(), "{args:?} should allow stdin IDs");
                    assert!(dry_run, "{args:?} should set dry_run");
                    assert_eq!(
                        format,
                        Some(OutputFormat::Json),
                        "{args:?} should parse JSON"
                    );
                }
                other => panic!(
                    "unexpected command for {args:?}: {:?}",
                    other.map(|_| "command")
                ),
            }
        }
    }

    #[test]
    fn all_needs_a_search_and_refuses_ids_and_async() {
        let id = uuid::Uuid::now_v7().to_string();
        let commands: [&[&str]; 4] = [
            &["mxr", "archive"],
            &["mxr", "read-archive"],
            &["mxr", "label", "Work"],
            &["mxr", "unlabel", "Work"],
        ];
        for command in commands {
            let with = |extra: &[&str]| -> Vec<String> {
                command
                    .iter()
                    .chain(extra)
                    .map(ToString::to_string)
                    .collect()
            };
            let parse = |extra: &[&str]| Cli::try_parse_from(with(extra));
            let cli = parse(&["--search", "from:x", "--all", "--dry-run"]).unwrap();
            let bulk = match cli.command {
                Some(
                    Command::Archive { bulk, .. }
                    | Command::ReadArchive { bulk, .. }
                    | Command::Label { bulk, .. }
                    | Command::Unlabel { bulk, .. },
                ) => bulk,
                other => panic!("unexpected command {:?}", other.map(|_| "command")),
            };
            assert!(bulk.all && !bulk.no_wait && bulk.preview_token.is_none());

            let refused: [&[&str]; 7] = [
                &["--all"],
                &["--all", &id],
                &["--search", "from:x", "--all", &id],
                &["--search", "from:x", "--all", "--async"],
                &["--search", "from:x", "--no-wait"],
                &["--search", "from:x", "--preview-token", "t"],
                &[
                    "--search",
                    "from:x",
                    "--all",
                    "--preview-token",
                    "t",
                    "--dry-run",
                ],
            ];
            for extra in refused {
                assert!(
                    parse(extra).is_err(),
                    "{command:?} {extra:?} should not parse"
                );
            }
            parse(&["--search", "from:x", "--all", "--yes", "--no-wait"]).unwrap();
            parse(&["--search", "from:x", "--all", "--preview-token", "t"]).unwrap();
        }
    }

    /// `--draft` and `--yes` are mutually exclusive so no added flag can
    /// turn a save-as-draft into a send. Covers all four compose-family
    /// commands, since each declares the conflict independently.
    #[test]
    fn draft_conflicts_with_yes_across_compose_family() {
        let cases: &[&[&str]] = &[
            &["mxr", "compose", "--to", "a@b.co", "--draft", "--yes"],
            &["mxr", "reply", "msg_1", "--draft", "--yes"],
            &["mxr", "reply-all", "msg_1", "--draft", "--yes"],
            &["mxr", "forward", "msg_1", "--draft", "--yes"],
        ];
        for args in cases {
            match Cli::try_parse_from(*args) {
                Ok(_) => panic!("--draft --yes must be rejected for {:?}", args[1]),
                Err(err) => assert_eq!(
                    err.kind(),
                    clap::error::ErrorKind::ArgumentConflict,
                    "expected a conflict error for {:?}, got {:?}",
                    args[1],
                    err.kind()
                ),
            }
        }
    }

    /// clap's own consistency check over the whole definition: catches a
    /// `conflicts_with`/`requires` naming an argument that does not exist, a
    /// group whose members do not exist, and duplicate long flags. Fails at the
    /// definition rather than at a user's first invocation.
    #[test]
    fn cli_definition_is_internally_consistent() {
        use clap::CommandFactory;
        Cli::command().debug_assert();
    }

    fn assert_compose_rejects(args: &[&str], kind: clap::error::ErrorKind) {
        let mut argv = vec!["mxr", "compose"];
        argv.extend_from_slice(args);
        match Cli::try_parse_from(argv).map(|_| ()) {
            Ok(()) => panic!("`mxr compose {}` must be rejected", args.join(" ")),
            Err(err) => assert_eq!(
                err.kind(),
                kind,
                "wrong error kind for `mxr compose {}`: {err}",
                args.join(" ")
            ),
        }
    }

    /// An HTML body and a markdown body are two different messages. Accepting
    /// both and silently picking one is how the wrong email gets sent.
    #[test]
    fn html_body_flags_conflict_with_the_markdown_body_flags() {
        use clap::error::ErrorKind::ArgumentConflict;
        assert_compose_rejects(&["--html-file", "b.html", "--body", "hi"], ArgumentConflict);
        assert_compose_rejects(&["--html-file", "b.html", "--body-stdin"], ArgumentConflict);
        assert_compose_rejects(&["--html-stdin", "--body", "hi"], ArgumentConflict);
        assert_compose_rejects(&["--html-stdin", "--body-stdin"], ArgumentConflict);
    }

    #[test]
    fn drafts_edit_parses_non_interactive_flags_and_rejects_body_conflict() {
        let parsed = Cli::try_parse_from([
            "mxr",
            "drafts",
            "edit",
            "draft-1",
            "--to",
            "alice@example.com",
            "--cc",
            "",
            "--subject",
            "Updated",
            "--body",
            "Hello",
            "--from",
            "alias@example.com",
            "--attach",
            "a.pdf",
            "--attach",
            "b.pdf",
            "--dry-run",
            "--format",
            "json",
        ])
        .unwrap();
        match parsed.command {
            Some(Command::Drafts {
                action:
                    Some(DraftsAction::Edit {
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
                    }),
                format,
                ..
            }) => {
                assert_eq!(draft_id, "draft-1");
                assert_eq!(to.as_deref(), Some("alice@example.com"));
                assert_eq!(cc.as_deref(), Some(""));
                assert_eq!(bcc, None);
                assert_eq!(subject.as_deref(), Some("Updated"));
                assert_eq!(body.as_deref(), Some("Hello"));
                assert!(!body_stdin);
                assert_eq!(from.as_deref(), Some("alias@example.com"));
                assert_eq!(attach, vec![PathBuf::from("a.pdf"), PathBuf::from("b.pdf")]);
                assert!(dry_run);
                assert_eq!(format, Some(OutputFormat::Json));
            }
            other => panic!("unexpected command: {:?}", other.map(|_| "command")),
        }

        let err = Cli::try_parse_from([
            "mxr",
            "drafts",
            "edit",
            "draft-1",
            "--body",
            "hi",
            "--body-stdin",
        ])
        .err()
        .unwrap();
        assert_eq!(err.kind(), clap::error::ErrorKind::ArgumentConflict);
    }

    #[test]
    fn keywords_command_parses_flags_and_rejects_clear_with_set() {
        let parsed = Cli::try_parse_from([
            "mxr",
            "keywords",
            "msg-1",
            "--set",
            "$Important",
            "CustomTag",
            "--format",
            "json",
        ])
        .unwrap();
        match parsed.command {
            Some(Command::Keywords {
                message_id,
                set,
                add,
                remove,
                clear,
                format,
            }) => {
                assert_eq!(message_id, "msg-1");
                assert_eq!(
                    set,
                    Some(vec!["$Important".to_string(), "CustomTag".to_string()])
                );
                assert!(add.is_empty());
                assert!(remove.is_empty());
                assert!(!clear);
                assert_eq!(format, Some(OutputFormat::Json));
            }
            other => panic!("unexpected command: {:?}", other.map(|_| "command")),
        }

        let err = Cli::try_parse_from(["mxr", "keywords", "msg-1", "--set", "a", "--clear"])
            .err()
            .unwrap();
        assert_eq!(err.kind(), clap::error::ErrorKind::ArgumentConflict);
    }
}
