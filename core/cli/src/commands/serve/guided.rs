use super::{
    ask_host, grants, hosting, key_access,
    state::{self, Hosting},
};
use crate::cli::{ServeAction, ServeClientAction, ServeKeyAction, ServePairAction};
use crate::commands::connect::{gateway_health, Health};
use crate::commands::remote_words::{access, ask, can_ask, check_code, day, host_name, time_left};
use crate::output::terminal_text;
use mxr_core::{RemoteCapability, RemoteSecret};
use mxr_protocol::{RemoteRequest, RemoteResponse, Request, ResponseData};
use serde::Serialize;
use std::fmt;

const NOT_CONFIRMED: &str = "Nothing changed. To go ahead, run it again with --confirm.";
const NOT_SHARED: &str = "This computer does not share its mail yet. Set it up: mxr serve setup";
const SHORT_ID: usize = 6;
const QR_MARGIN: usize = 4;

pub(super) async fn run(action: ServeAction) -> anyhow::Result<()> {
    match action {
        ServeAction::Status => status().await,
        ServeAction::Setup {
            public_origin,
            listen,
            dry_run,
            confirm,
        } => setup(public_origin, listen, Consent::new(dry_run, confirm)).await,
        ServeAction::Link => link().await,
        ServeAction::Approve {
            request,
            dry_run,
            confirm,
        } => answer(request, true, Consent::new(dry_run, confirm)).await,
        ServeAction::Reject {
            request,
            dry_run,
            confirm,
        } => answer(request, false, Consent::new(dry_run, confirm)).await,
        ServeAction::Pair {
            action: ServePairAction::List,
        } => {
            show_waiting(&open(waiting().await?));
            Ok(())
        }
        ServeAction::Pair {
            action:
                ServePairAction::Approve {
                    request_id,
                    dry_run,
                    confirm,
                },
        } => answer(Some(request_id), true, Consent::new(dry_run, confirm)).await,
        ServeAction::Devices { action: None } => show_devices().await,
        ServeAction::Devices {
            action:
                Some(ServeClientAction::Remove {
                    device,
                    dry_run,
                    confirm,
                }),
        } => remove(device, Consent::new(dry_run, confirm)).await,
        ServeAction::Devices {
            action:
                Some(ServeClientAction::Grant {
                    device,
                    allow_send,
                    allow_triage,
                    allow_ai,
                    allow_admin,
                    dry_run,
                    confirm,
                }),
        } => {
            grant(
                &device,
                grants(allow_send, allow_triage, allow_ai, allow_admin),
                Consent::new(dry_run, confirm),
            )
            .await
        }
        ServeAction::Start { dry_run, confirm } => start(Consent::new(dry_run, confirm)).await,
        ServeAction::Stop {
            all,
            dry_run,
            confirm,
        } => stop(all, Consent::new(dry_run, confirm)).await,
        ServeAction::Supervised => super::runner::supervised().await,
        ServeAction::Key {
            action:
                ServeKeyAction::Create {
                    name,
                    read_only,
                    no_send,
                    no_triage,
                    no_ai,
                    allow_admin,
                },
        } => {
            create_key(
                name,
                key_access(read_only, no_send, no_triage, no_ai, allow_admin),
            )
            .await
        }
        ServeAction::Key {
            action: ServeKeyAction::List,
        } => show_keys().await,
        ServeAction::Key {
            action:
                ServeKeyAction::Revoke {
                    key,
                    dry_run,
                    confirm,
                },
        } => {
            let all = devices().await?;
            let key = find_key(&all, &key)?.clone();
            remove_device(&all, key, Consent::new(dry_run, confirm)).await
        }
    }
}

#[derive(Clone, Copy)]
struct Consent {
    dry_run: bool,
    confirm: bool,
}

impl Consent {
    fn new(dry_run: bool, confirm: bool) -> Self {
        Self { dry_run, confirm }
    }
    fn is_preview(self) -> bool {
        self.dry_run || (!self.confirm && !can_ask())
    }
    fn get(self, question: &str, default: bool) -> anyhow::Result<bool> {
        if self.confirm {
            return Ok(true);
        }
        if self.is_preview() {
            println!("{NOT_CONFIRMED}");
            return Ok(false);
        }
        if ask(question, default)? {
            return Ok(true);
        }
        println!("Nothing changed.");
        Ok(false)
    }
}

enum Sharing {
    Off,
    Installed(Box<Hosting>),
    Manual(state::Foreground),
}

impl Sharing {
    fn origin(&self) -> Option<&str> {
        match self {
            Self::Off => None,
            Self::Installed(config) => Some(&config.public_origin),
            Self::Manual(gateway) => Some(&gateway.public_origin),
        }
    }
}

async fn sharing() -> anyhow::Result<Sharing> {
    let installed = state::read()?;
    if let Some(config) = installed.as_ref().filter(|config| config.enabled) {
        return Ok(Sharing::Installed(Box::new(config.clone())));
    }
    if let Some(gateway) = state::foreground() {
        if hosting::gateway_answers(
            &format!("http://{}", gateway.listen),
            &mxr_config::socket_path(),
        )
        .await
        {
            return Ok(Sharing::Manual(gateway));
        }
    }
    Ok(installed.map_or(Sharing::Off, |config| Sharing::Installed(Box::new(config))))
}

fn refuse_borrowed_mail() -> anyhow::Result<()> {
    use mxr_config::connection_state;
    let selected = connection_state::read(&connection_state::path())?.selected;
    let Some(saved) = selected
        .filter(|_| crate::server::selected_daemon_target().is_ok_and(|target| target.is_remote()))
    else {
        return Ok(());
    };
    anyhow::bail!(
        "This computer reads its mail from {0}. Add your devices there instead. To share this computer's own mail, first run: mxr connect --local",
        host_name(&saved.origin)
    )
}

async fn setup(
    origin: Option<String>,
    listen: Option<std::net::SocketAddr>,
    consent: Consent,
) -> anyhow::Result<()> {
    refuse_borrowed_mail()?;
    if origin.is_none() {
        if let Sharing::Manual(gateway) = sharing().await? {
            println!(
                "This computer already shares its mail at {}, through a gateway you run yourself (mxr serve --foreground).",
                gateway.public_origin
            );
            show_next_steps(&gateway.public_origin);
            return Ok(());
        }
    }
    if consent.is_preview() {
        anyhow::ensure!(
            hosting::workspace().await.is_ok(),
            "mxr is not running on this computer, so there is no plan to show. Start it with mxr daemon, then try again"
        );
    } else if !super::daemon_desired_stopped()? {
        crate::server::ensure_daemon_running().await?;
    }
    let plan = hosting::plan(origin.clone(), listen).await?;
    if plan.is_installed() && hosting::answers_publicly(&plan.config).await.is_ok() {
        println!(
            "This computer already shares its mail at {}",
            plan.config.public_origin
        );
        show_next_steps(&plan.config.public_origin);
        return Ok(());
    }
    println!("This shares the mail on this computer with your other devices.");
    println!();
    println!("  Address   {}", plan.config.public_origin);
    println!("  Reach     Only devices on your Tailscale network. It is not open to the internet");
    match active(devices().await.unwrap_or_default()).len() {
        0 => println!("  Access    Nobody, until you let each device in"),
        1 => println!("  Access    The device on your list. See it: mxr serve devices"),
        some => {
            println!("  Access    The {some} devices on your list. See them: mxr serve devices");
        }
    }
    println!("  Runs      In the background, and {}", starts_words());
    println!();
    note_missing_accounts().await;
    if !consent.get("Share it?", true)? {
        return Ok(());
    }
    let _lock = state::lock()?;
    let shown = plan.config;
    let plan = hosting::plan(origin, listen).await?;
    anyhow::ensure!(
        plan.config.public_origin == shown.public_origin && plan.config.listen == shown.listen,
        "Another program took {} or its local port before you answered, so nothing changed. Run mxr serve setup again",
        shown.public_origin
    );
    anyhow::ensure!(
        plan.config.workspace == shown.workspace,
        "The mail on this computer was replaced before you answered, so nothing changed. Check it, then run mxr serve setup again"
    );
    let config = hosting::apply(plan, &show_step).await?;
    println!();
    println!("Done. Your mail is at {}", config.public_origin);
    show_next_steps(&config.public_origin);
    Ok(())
}

fn show_step(text: &str) {
    println!("{text}...");
}

fn starts_words() -> &'static str {
    if cfg!(target_os = "macos") {
        "starts by itself when you log in"
    } else {
        "starts by itself after a restart"
    }
}

async fn note_missing_accounts() {
    if let Ok(ResponseData::Accounts { accounts }) = hosting::local(Request::ListAccounts).await {
        if accounts.is_empty() {
            println!("This computer has no mail account yet, so there is no mail to share. Add one: mxr setup");
            println!();
        }
    }
}

fn show_next_steps(origin: &str) {
    println!();
    println!("To add a phone or a browser, run here:   mxr serve link");
    println!(
        "To add a computer, run on that computer: mxr connect {}",
        host_name(origin)
    );
}

async fn status() -> anyhow::Result<()> {
    let sharing = sharing().await?;
    let reachable = match hosting::workspace().await {
        Ok(_) => true,
        Err(error) if matches!(sharing, Sharing::Off) => {
            println!("{NOT_SHARED}");
            tracing::debug!(%error, "local daemon unavailable for hosting status");
            return Ok(());
        }
        Err(_) => false,
    };
    match &sharing {
        Sharing::Off => println!("{NOT_SHARED}"),
        Sharing::Manual(gateway) => {
            println!("This computer shares its mail");
            println!("  Address   {}", gateway.public_origin);
            println!("  Now       {}", manual_words(gateway, reachable).await);
        }
        Sharing::Installed(config) => {
            let (title, now) = state_words(config, reachable).await;
            println!("{title}");
            println!("  Address   {}", config.public_origin);
            println!("  Now       {now}");
        }
    }
    if !reachable {
        return Ok(());
    }
    let waiting = open(waiting().await?);
    if !waiting.is_empty() {
        println!();
        show_waiting(&waiting);
    }
    let devices = active(devices().await?);
    if !devices.is_empty() {
        println!();
        show_device_table(&devices);
    }
    let stopped = matches!(&sharing, Sharing::Installed(config) if !config.enabled);
    if let (Some(origin), true, false) = (sharing.origin(), waiting.is_empty(), stopped) {
        show_next_steps(origin);
    }
    Ok(())
}

async fn manual_words(gateway: &state::Foreground, reachable: bool) -> &'static str {
    if !reachable {
        return "Not working: mxr is not running here. Start it: mxr daemon";
    }
    if hosting::gateway_answers(&gateway.public_origin, &mxr_config::socket_path()).await {
        "Working, through a gateway you run yourself"
    } else {
        "Not reachable from other devices: this address does not lead to your gateway. Check your HTTPS proxy"
    }
}

async fn state_words(config: &Hosting, reachable: bool) -> (&'static str, String) {
    if !config.enabled {
        return (
            "This computer has stopped sharing its mail",
            "Stopped. Start again: mxr serve start".into(),
        );
    }
    let title = "This computer shares its mail";
    if !reachable {
        return (
            title,
            "Not working: mxr is not running here. Start it: mxr serve start".into(),
        );
    }
    if hosting::answers_publicly(config).await.is_ok() {
        return (title, "Working".into());
    }
    let now =
        if hosting::gateway_answers(&format!("http://{}", config.listen), &config.socket).await {
            "Not reachable from other devices. Check that Tailscale is signed in: tailscale status"
        } else {
            "Not working: the sharing service is not running. Start it: mxr serve start"
        };
    (title, now.into())
}

pub(super) struct SignInLink {
    pub url: String,
    pub expires_at: i64,
}

pub(super) async fn sign_in_link() -> anyhow::Result<SignInLink> {
    let sharing = sharing().await?;
    let (origin, socket) = match &sharing {
        Sharing::Off => anyhow::bail!(NOT_SHARED),
        Sharing::Installed(config) if !config.enabled => {
            anyhow::bail!("Sharing is stopped on this computer. Start it: mxr serve start")
        }
        Sharing::Installed(config) => (&config.public_origin, config.socket.clone()),
        Sharing::Manual(gateway) => (&gateway.public_origin, mxr_config::socket_path()),
    };
    let host = host_name(origin);
    match gateway_health(origin).await {
        Ok(Health::Gateway(body)) if hosting::serves(&body, &socket) => {}
        Ok(Health::NotReady) => anyhow::bail!(
            "{host} does not work at the moment, so no link was made. Find out why: mxr serve status"
        ),
        Ok(_) => anyhow::bail!(
            "{host} leads to something other than the mail on this computer, so no link was made. Find out why: mxr serve status"
        ),
        Err(_) => eprintln!(
            "This computer cannot reach {host} itself, so the link may not work. To check: mxr serve status"
        ),
    }
    match ask_host(RemoteRequest::IssueQrTicket {
        created_by: "host".into(),
    })
    .await?
    {
        RemoteResponse::QrTicket { ticket, expires_at } => Ok(SignInLink {
            url: ticket_url(origin, &ticket),
            expires_at,
        }),
        _ => anyhow::bail!("Unexpected response from the local daemon"),
    }
}

fn ticket_url(origin: &str, ticket: &RemoteSecret) -> String {
    format!("{origin}/#mxr-ticket={}", ticket.expose())
}

async fn link() -> anyhow::Result<()> {
    let link = sign_in_link().await?;
    println!("Scan this with a phone that is on your Tailscale network:");
    println!();
    print!("{}", terminal_qr(&link.url)?);
    println!();
    println!("Or open this link in a browser on another device:");
    println!("{}", link.url);
    println!();
    println!(
        "It works once, for {}. Whoever opens it gets full access to this mail and its devices, so do not share it.",
        time_left(link.expires_at)
    );
    Ok(())
}

fn terminal_qr(text: &str) -> anyhow::Result<String> {
    let code = qrcode::QrCode::new(text.as_bytes())
        .map_err(|error| anyhow::anyhow!("Cannot draw the QR code: {error}"))?;
    let width = code.width();
    let colors = code.to_colors();
    let dark = |x: usize, y: usize| {
        let inside = |at: usize| at.checked_sub(QR_MARGIN).filter(|at| *at < width);
        matches!((inside(x), inside(y)), (Some(x), Some(y)) if colors[y * width + x] == qrcode::Color::Dark)
    };
    let side = width + 2 * QR_MARGIN;
    let mut out = String::new();
    for y in (0..side).step_by(2) {
        out.push_str("\x1b[38;2;0;0;0;48;2;255;255;255m");
        for x in 0..side {
            out.push(match (dark(x, y), dark(x, y + 1)) {
                (true, true) => '█',
                (true, false) => '▀',
                (false, true) => '▄',
                (false, false) => ' ',
            });
        }
        out.push_str("\x1b[0m\n");
    }
    Ok(out)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum WaitingKind {
    Computer,
    Browser,
}

#[derive(Debug, Clone, Serialize)]
pub(super) struct Waiting {
    pub kind: WaitingKind,
    pub request_id: String,
    pub name: String,
    pub code: String,
    pub capabilities: Vec<RemoteCapability>,
    pub approved: bool,
    pub expires_at: i64,
}

impl fmt::Display for Waiting {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}, check code {}",
            terminal_text(&self.name),
            self.shown_code()
        )
    }
}

impl Waiting {
    fn shown_code(&self) -> String {
        match self.kind {
            WaitingKind::Computer => check_code(&self.code),
            WaitingKind::Browser => self.code.clone(),
        }
    }
    fn wants(&self) -> String {
        match self.kind {
            WaitingKind::Computer => access(&self.capabilities),
            WaitingKind::Browser => "Full mail access, manages devices".into(),
        }
    }
    fn code_matches(&self, query: &str) -> bool {
        let query = plain_code(query);
        !query.is_empty()
            && (query == plain_code(&self.code) || query == plain_code(&self.shown_code()))
    }
}

fn plain_code(code: &str) -> String {
    code.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

pub(super) async fn waiting() -> anyhow::Result<Vec<Waiting>> {
    let RemoteResponse::Pairings { pairings } = ask_host(RemoteRequest::Pairings).await? else {
        anyhow::bail!("Unexpected response from the local daemon");
    };
    let RemoteResponse::BrowserApprovals { approvals } =
        ask_host(RemoteRequest::ListBrowserApprovals).await?
    else {
        anyhow::bail!("Unexpected response from the local daemon");
    };
    let computers = pairings.into_iter().map(|pairing| Waiting {
        kind: WaitingKind::Computer,
        request_id: pairing.request_id,
        name: pairing.name,
        code: pairing.challenge,
        capabilities: pairing.capabilities,
        approved: pairing.approved,
        expires_at: pairing.expires_at,
    });
    let browsers = approvals.into_iter().map(|approval| Waiting {
        kind: WaitingKind::Browser,
        request_id: approval.request_id,
        name: approval.device_name,
        code: approval.code,
        capabilities: Vec::new(),
        approved: approval.approved,
        expires_at: approval.expires_at,
    });
    Ok(computers.chain(browsers).collect())
}

fn open(waiting: Vec<Waiting>) -> Vec<Waiting> {
    waiting.into_iter().filter(|one| !one.approved).collect()
}

fn show_waiting(waiting: &[Waiting]) {
    if waiting.is_empty() {
        println!("Nothing is waiting for approval.");
        return;
    }
    println!("Waiting for approval");
    for one in waiting {
        println!("  {}", terminal_text(&one.name));
        println!("    Check code   {}", one.shown_code());
        println!("    Wants        {}", one.wants());
        println!("    Time left    {}", time_left(one.expires_at));
    }
    println!();
    println!("Let one in:     mxr serve approve");
    println!("Turn one away:  mxr serve reject");
}

pub(super) fn find_waiting<'a>(
    waiting: &'a [Waiting],
    query: &str,
    by_name: bool,
) -> anyhow::Result<&'a Waiting> {
    if let Some(one) = waiting
        .iter()
        .find(|one| one.request_id == query || one.code_matches(query))
    {
        return Ok(one);
    }
    let named: Vec<_> = waiting
        .iter()
        .filter(|one| one.name.eq_ignore_ascii_case(query))
        .collect();
    match named.as_slice() {
        [] => anyhow::bail!("Nothing with that code, name or id is waiting. See what is: mxr serve"),
        [_, ..] if !by_name => anyhow::bail!(
            "A name is not proof of who asks. With --confirm, give the check code that the other device shows"
        ),
        [one] => Ok(one),
        _ => anyhow::bail!(
            "More than one device named {query} is waiting. Give the check code that yours shows"
        ),
    }
}

pub(super) async fn settle(one: &Waiting, approve: bool) -> anyhow::Result<()> {
    let request_id = one.request_id.clone();
    ask_host(match (one.kind, approve) {
        (WaitingKind::Computer, true) => RemoteRequest::ApprovePairing {
            request_id,
            dry_run: false,
        },
        (WaitingKind::Computer, false) => RemoteRequest::RejectPairing { request_id },
        (WaitingKind::Browser, true) => RemoteRequest::ApproveBrowserApproval {
            request_id,
            approved_by: "host".into(),
        },
        (WaitingKind::Browser, false) => RemoteRequest::RejectBrowserApproval { request_id },
    })
    .await?;
    Ok(())
}

async fn answer(query: Option<String>, approve: bool, consent: Consent) -> anyhow::Result<()> {
    let all = waiting().await?;
    let waiting = if approve { open(all) } else { all };
    if waiting.is_empty() {
        println!("Nothing is waiting for approval.");
        if let Some(origin) = sharing().await?.origin() {
            println!(
                "On the computer you want to add, run: mxr connect {}",
                host_name(origin)
            );
        }
        return Ok(());
    }
    let one = match query {
        Some(query) => find_waiting(&waiting, &query, !consent.confirm)?.clone(),
        None if consent.confirm => anyhow::bail!(
            "With --confirm, give the check code that the other device shows: mxr serve {} CODE --confirm",
            if approve { "approve" } else { "reject" }
        ),
        None if waiting.len() == 1 || !can_ask() => {
            if !can_ask() {
                show_waiting(&waiting);
                return Ok(());
            }
            waiting[0].clone()
        }
        None => choose("Which one?", waiting)?,
    };
    let name = terminal_text(&one.name);
    println!("{name} asks to use the mail on this computer.");
    println!();
    println!("  Check code   {}", one.shown_code());
    println!("  Access       {}", one.wants());
    println!("  Time left    {}", time_left(one.expires_at));
    println!();
    let go = if approve {
        println!("Let it in only if it shows the same check code now.");
        consent.get("Does the code match? Let it in?", false)?
    } else {
        consent.get("Turn it away?", true)?
    };
    if !go {
        return Ok(());
    }
    settle(&one, approve).await?;
    if approve {
        println!("Approved. {name} finishes connecting by itself.");
        println!("To end its access later: mxr serve devices remove");
    } else {
        println!("Turned {name} away.");
    }
    Ok(())
}

fn choose<T: fmt::Display>(question: &str, options: Vec<T>) -> anyhow::Result<T> {
    use inquire::InquireError::{OperationCanceled, OperationInterrupted};
    match inquire::Select::new(question, options).prompt() {
        Ok(chosen) => Ok(chosen),
        Err(OperationCanceled | OperationInterrupted) => anyhow::bail!("Nothing changed"),
        Err(error) => Err(error.into()),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Computer,
    Browser,
    Passkey,
    Key,
}

impl fmt::Display for Kind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Computer => "Computer or app",
            Self::Browser => "Signed-in browser",
            Self::Passkey => "Passkey",
            Self::Key => "Access key",
        })
    }
}

#[derive(Debug, Clone)]
pub(super) struct Device {
    pub kind: Kind,
    pub id: String,
    pub name: String,
    pub access: String,
    pub since: i64,
    pub ended: bool,
    pub passkey_id: Option<String>,
}

impl Device {
    fn short_id(&self) -> &str {
        let start = self
            .id
            .char_indices()
            .rev()
            .nth(SHORT_ID - 1)
            .map_or(0, |(at, _)| at);
        &self.id[start..]
    }
}

impl fmt::Display for Device {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} ({}, added {}, id {})",
            terminal_text(&self.name),
            self.kind.to_string().to_lowercase(),
            day(self.since),
            self.short_id()
        )
    }
}

pub(super) async fn devices() -> anyhow::Result<Vec<Device>> {
    let unexpected = || anyhow::anyhow!("Unexpected response from the local daemon");
    let RemoteResponse::Clients { clients } = ask_host(RemoteRequest::Clients).await? else {
        return Err(unexpected());
    };
    let RemoteResponse::Clients { clients: keys } = ask_host(RemoteRequest::AccessKeys).await?
    else {
        return Err(unexpected());
    };
    let RemoteResponse::Passkeys { passkeys, .. } = ask_host(RemoteRequest::ListPasskeys).await?
    else {
        return Err(unexpected());
    };
    let RemoteResponse::BrowserSessions { sessions } =
        ask_host(RemoteRequest::BrowserSessions).await?
    else {
        return Err(unexpected());
    };
    let now = chrono::Utc::now().timestamp();
    let key_ids: std::collections::HashSet<_> = keys.into_iter().map(|key| key.client_id).collect();
    let owner = "Full mail access, manages devices";
    let parent_access: std::collections::HashMap<_, _> = clients
        .iter()
        .map(|client| (client.client_id.clone(), access(&client.capabilities)))
        .collect();
    let browsers = sessions.into_iter().map(|session| Device {
        kind: Kind::Browser,
        access: session
            .parent_client_id
            .as_ref()
            .and_then(|id| parent_access.get(id).cloned())
            .unwrap_or_else(|| owner.into()),
        id: session.session_id,
        name: session.label,
        since: session.created_at,
        ended: false,
        passkey_id: session.passkey_id,
    });
    let passkeys = passkeys.into_iter().map(|passkey| Device {
        kind: Kind::Passkey,
        id: passkey.record.credential_id,
        name: passkey.record.name,
        access: owner.into(),
        since: passkey.record.created_at,
        ended: false,
        passkey_id: None,
    });
    let clients = clients.into_iter().map(|client| Device {
        kind: if key_ids.contains(&client.client_id) {
            Kind::Key
        } else {
            Kind::Computer
        },
        access: access(&client.capabilities),
        since: client.created_at,
        ended: client.revoked_at.is_some() || client.expires_at <= now,
        id: client.client_id,
        name: client.name,
        passkey_id: None,
    });
    Ok(clients.chain(browsers).chain(passkeys).collect())
}

pub(super) fn find_key<'a>(devices: &'a [Device], query: &str) -> anyhow::Result<&'a Device> {
    let keys = devices.iter().filter(|device| device.kind == Kind::Key);
    match_among(keys.collect(), query)?.ok_or_else(|| {
        anyhow::anyhow!("No access key has the name or id {query}. List them: mxr serve key list")
    })
}

fn active(devices: Vec<Device>) -> Vec<Device> {
    devices.into_iter().filter(|device| !device.ended).collect()
}

fn find_device<'a>(devices: &'a [Device], query: &str) -> anyhow::Result<&'a Device> {
    match_device(devices, query)?.ok_or_else(|| {
        anyhow::anyhow!("No device or key has the name or id {query}. List them: mxr serve devices")
    })
}

pub(super) fn match_device<'a>(
    devices: &'a [Device],
    query: &str,
) -> anyhow::Result<Option<&'a Device>> {
    match_among(devices.iter().collect(), query)
}

fn match_among<'a>(mut found: Vec<&'a Device>, query: &str) -> anyhow::Result<Option<&'a Device>> {
    if let Some(device) = found.iter().find(|device| device.id == query) {
        return Ok(Some(device));
    }
    found.retain(|device| {
        !device.ended && (device.short_id() == query || device.name.eq_ignore_ascii_case(query))
    });
    match found.as_slice() {
        [device] => Ok(Some(device)),
        [] => Ok(None),
        _ => anyhow::bail!(
            "{} devices match {query}. Use the id instead:\n{}",
            found.len(),
            found
                .iter()
                .map(|device| format!("  {}  {device}", device.id))
                .collect::<Vec<_>>()
                .join("\n")
        ),
    }
}

fn show_device_table(devices: &[Device]) {
    let rows: Vec<[String; 5]> = devices
        .iter()
        .map(|device| {
            [
                terminal_text(&device.name).to_string(),
                device.kind.to_string(),
                device.access.clone(),
                day(device.since),
                device.short_id().to_owned(),
            ]
        })
        .collect();
    let head = ["Name", "Kind", "Access", "Added", "Id"].map(ToOwned::to_owned);
    let widths: Vec<usize> = (0..head.len())
        .map(|column| {
            rows.iter()
                .chain([&head])
                .map(|row| row[column].chars().count())
                .max()
                .unwrap_or_default()
        })
        .collect();
    println!("Can use this mail");
    for row in [&head].into_iter().chain(&rows) {
        let line: String = row
            .iter()
            .zip(&widths)
            .map(|(cell, width)| format!("  {cell}{}", " ".repeat(width - cell.chars().count())))
            .collect();
        println!("{}", line.trim_end());
    }
}

async fn show_devices() -> anyhow::Result<()> {
    let devices = active(devices().await?);
    if devices.is_empty() {
        println!("No other device can use this mail.");
        if let Some(origin) = sharing().await?.origin() {
            show_next_steps(origin);
        }
        return Ok(());
    }
    show_device_table(&devices);
    println!();
    println!("Remove one:  mxr serve devices remove NAME");
    Ok(())
}

async fn show_keys() -> anyhow::Result<()> {
    let keys: Vec<_> = active(devices().await?)
        .into_iter()
        .filter(|device| device.kind == Kind::Key)
        .collect();
    if keys.is_empty() {
        println!("There are no access keys.");
        println!("To sign in a phone or browser you do not need one: mxr serve link");
        return Ok(());
    }
    show_device_table(&keys);
    println!();
    println!("Revoke one:  mxr serve key revoke NAME");
    Ok(())
}

pub(super) async fn end_access(device: &Device) -> anyhow::Result<()> {
    let id = device.id.clone();
    ask_host(match device.kind {
        Kind::Browser => RemoteRequest::EndBrowserSession { session_id: id },
        Kind::Passkey => RemoteRequest::DeletePasskey { credential_id: id },
        Kind::Computer | Kind::Key => RemoteRequest::RevokeClient {
            client_id: id,
            dry_run: false,
        },
    })
    .await?;
    Ok(())
}

async fn remove(query: Option<String>, consent: Consent) -> anyhow::Result<()> {
    let all = devices().await?;
    let device = match query {
        Some(query) => find_device(&all, &query)?.clone(),
        None => {
            let live = active(all.clone());
            if live.is_empty() {
                println!("No other device can use this mail.");
                return Ok(());
            }
            anyhow::ensure!(
                can_ask() && !consent.confirm,
                "Name the device to remove. List them: mxr serve devices"
            );
            choose("Remove which one?", live)?
        }
    };
    remove_device(&all, device, consent).await
}

async fn remove_device(all: &[Device], device: Device, consent: Consent) -> anyhow::Result<()> {
    let name = terminal_text(&device.name).to_string();
    if device.ended {
        println!("{name} has no access any more. There is nothing to remove.");
        return Ok(());
    }
    println!("{device}");
    println!(
        "{}",
        match device.kind {
            Kind::Browser => "This signs it out within a few seconds.",
            Kind::Passkey => "Nobody can sign in with this passkey again, and browsers it signed in are signed out.",
            Kind::Computer | Kind::Key =>
                "This ends its access within a few seconds, and signs out browsers that signed in with it.",
        }
    );
    println!("Your mail stays on this computer.");
    if !consent.get("Remove it?", false)? {
        return Ok(());
    }
    end_access(&device).await?;
    println!("Removed {name}.");
    if let Some(passkey) = device
        .passkey_id
        .as_ref()
        .and_then(|id| all.iter().find(|one| &one.id == id))
    {
        println!(
            "It can sign in again with its passkey. If the device is lost, remove that too: mxr serve devices remove {}",
            passkey.short_id()
        );
    }
    Ok(())
}

pub(super) fn ensure_grantable(device: &Device) -> anyhow::Result<()> {
    anyhow::ensure!(
        matches!(device.kind, Kind::Computer | Kind::Key),
        "{} already has full access",
        terminal_text(&device.name)
    );
    Ok(())
}

async fn grant(
    query: &str,
    capabilities: Vec<RemoteCapability>,
    consent: Consent,
) -> anyhow::Result<()> {
    let devices = devices().await?;
    let device = find_device(&devices, query)?;
    ensure_grantable(device)?;
    let request = |dry_run| RemoteRequest::GrantClient {
        client_id: device.id.clone(),
        capabilities: capabilities.clone(),
        dry_run,
    };
    let RemoteResponse::Client { client, .. } = ask_host(request(true)).await? else {
        anyhow::bail!("Unexpected response from the local daemon");
    };
    println!("{}", terminal_text(&device.name));
    println!("  Now     {}", device.access);
    println!("  After   {}", access(&client.capabilities));
    if !consent.get("Change it?", false)? {
        return Ok(());
    }
    ask_host(request(false)).await?;
    println!("Done.");
    Ok(())
}

async fn create_key(name: String, capabilities: Vec<RemoteCapability>) -> anyhow::Result<()> {
    let sharing = sharing().await?;
    let RemoteResponse::AccessKey { client, access_key } =
        ask_host(RemoteRequest::CreateAccessKey { name, capabilities }).await?
    else {
        anyhow::bail!("Unexpected response from the local daemon");
    };
    println!("{}", access_key.expose());
    println!();
    println!("Save it now, for example in your password manager. mxr does not show it again.");
    println!("  Name     {}", terminal_text(&client.name));
    println!("  Access   {}", access(&client.capabilities));
    if let Some(origin) = sharing.origin() {
        println!("  Use at   {origin}");
    }
    if !client.capabilities.contains(&RemoteCapability::RemoteAdmin) {
        println!();
        println!("A browser signed in with this key cannot add a passkey. For a phone or browser of your own, use mxr serve link instead.");
    }
    Ok(())
}

async fn start(consent: Consent) -> anyhow::Result<()> {
    let config = match sharing().await? {
        Sharing::Off => anyhow::bail!(NOT_SHARED),
        Sharing::Manual(gateway) => {
            println!(
                "This computer already shares its mail at {}, through a gateway you run yourself.",
                gateway.public_origin
            );
            return Ok(());
        }
        Sharing::Installed(config) => config,
    };
    if config.enabled
        && config.service_previous_digest.is_none()
        && config.executable == std::env::current_exe()?
        && hosting::answers_publicly(&config).await.is_ok()
    {
        println!(
            "This computer already shares its mail at {}",
            config.public_origin
        );
        return Ok(());
    }
    println!(
        "This shares the mail on this computer again at {}",
        config.public_origin
    );
    println!("Devices that had access have it again.");
    if !consent.get("Start?", true)? {
        return Ok(());
    }
    let config = hosting::resume(&show_step).await?;
    println!("Done. Your mail is at {}", config.public_origin);
    Ok(())
}

async fn stop(all: bool, consent: Consent) -> anyhow::Result<()> {
    let config = match sharing().await? {
        Sharing::Off => {
            println!("This computer does not share its mail.");
            return Ok(());
        }
        Sharing::Manual(_) => anyhow::bail!(
            "You run this gateway yourself (mxr serve --foreground). Stop it where you started it"
        ),
        Sharing::Installed(config) => config,
    };
    let still_up = config.mapping_installed
        || hosting::gateway_answers(&format!("http://{}", config.listen), &config.socket).await;
    let mail_runs = all && hosting::local(Request::GetStatus).await.is_ok();
    if !config.enabled && !still_up && !mail_runs && (!all || !config.daemon_enabled) {
        println!("Sharing is already stopped. Start again: mxr serve start");
        return Ok(());
    }
    println!(
        "Your other devices lose this mail until you start again. They stay on the list, so nobody has to sign in again."
    );
    println!(
        "{}",
        if all {
            "mxr also stops on this computer: no mail arrives, and scheduled mail waits."
        } else {
            "Mail on this computer keeps working."
        }
    );
    if !consent.get("Stop sharing?", false)? {
        return Ok(());
    }
    hosting::halt(all, true).await.map_err(|error| {
        anyhow::anyhow!(
            "{error:#}\nSharing may still be on in part. To finish, run {} again",
            if all {
                "mxr serve stop --all"
            } else {
                "mxr serve stop"
            }
        )
    })?;
    println!("Stopped. Start again: mxr serve start");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{find_key, find_waiting, match_device, Device, Kind, Waiting, WaitingKind};

    fn waiting(id: &str, name: &str, code: &str) -> Waiting {
        Waiting {
            kind: WaitingKind::Computer,
            request_id: id.into(),
            name: name.into(),
            code: code.into(),
            capabilities: Vec::new(),
            approved: false,
            expires_at: 0,
        }
    }

    #[test]
    fn a_script_approves_by_code_and_never_by_a_name_that_any_device_can_choose() {
        let all = [
            waiting("first", "laptop", &"ab12cd34ef56".repeat(5)),
            waiting("second", "laptop", &"0000cd34ef56".repeat(5)),
            waiting("third", "phone", &"9999cd34ef56".repeat(5)),
        ];
        let id = |query, by_name| {
            find_waiting(&all, query, by_name)
                .map(|one| one.request_id.clone())
                .ok()
        };
        assert_eq!(id("AB12 cd34 ef56", false), Some("first".into()));
        assert_eq!(id("phone", false), None);
        assert_eq!(id("phone", true), Some("third".into()));
        assert_eq!(id("laptop", true), None);
        assert_eq!(id("ab12", true), None);
    }

    #[test]
    fn a_key_named_like_the_id_of_a_computer_never_selects_that_computer() {
        let device = |kind, id: &str, name: &str| Device {
            kind,
            id: id.into(),
            name: name.into(),
            access: String::new(),
            since: 0,
            ended: false,
            passkey_id: None,
        };
        let all = [
            device(
                Kind::Computer,
                "01a2cc02-71fb-74ee-b777-657b1cc0ffee",
                "laptop",
            ),
            device(Kind::Key, "01a2cc02-71fb-74ee-b777-657b1c000001", "c0ffee"),
        ];
        assert_eq!(find_key(&all, "c0ffee").unwrap().id, all[1].id);
        assert!(find_key(&all, &all[0].id).is_err());
        assert!(match_device(&all, "c0ffee").is_err());
    }
}
