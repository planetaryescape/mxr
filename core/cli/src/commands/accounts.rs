use crate::cli::{AccountsAction, AddressesOp, OutputFormat};
use crate::commands::daemon_response_error;
use crate::ipc_client::IpcClient;
use crate::output::{jsonl, print_json, resolve_format};
use mxr_core::id::AccountId;
use mxr_core::types::AccountAddress;
use mxr_protocol::{
    AccountConfigData, AccountDiscoveryData, AccountIdentityData, AccountOperationResult,
    AccountSendConfigData, AccountSourceData, AccountSummaryData, AccountSyncConfigData,
    AuthFlowData, AuthSessionData, AuthSessionStateData, DiscoveredProviderData,
    DiscoveredServerData, GmailCredentialSourceData, Request, Response, ResponseData, TlsMode,
};
use std::io::IsTerminal;
use std::time::Duration;

pub async fn run(
    action: Option<AccountsAction>,
    format: Option<OutputFormat>,
    host: &dyn crate::DaemonHost,
) -> anyhow::Result<()> {
    if matches!(
        action,
        Some(
            AccountsAction::Add { .. }
                | AccountsAction::Test { .. }
                | AccountsAction::Discover { .. }
                | AccountsAction::Reauth { .. }
                | AccountsAction::Disable { .. }
                | AccountsAction::Remove { .. }
                | AccountsAction::Identity { .. }
        )
    ) && !matches!(
        crate::server::resolve_daemon_addr()?,
        mxr_transport::TransportAddr::Unix(_)
    ) {
        anyhow::bail!("Account provisioning and credential/config maintenance are unsupported through a selected remote daemon; run account setup on the daemon host. `accounts repair` remains explicit local maintenance.");
    }
    match action {
        None => list_accounts(format).await?,
        Some(AccountsAction::Add {
            provider,
            account_name,
            email,
            display_name,
            gmail_bundled,
            gmail_client_id,
            gmail_client_secret,
            imap_host,
            imap_port,
            imap_no_auth,
            imap_username,
            imap_password,
            imap_max_connections,
            imap_no_tls,
            imap_tls_cert_sha256,
            smtp_host,
            smtp_port,
            smtp_no_auth,
            smtp_username,
            smtp_password,
        }) => {
            let args = AddArgs {
                account_name,
                email,
                display_name,
                gmail_bundled,
                gmail_client_id,
                gmail_client_secret,
                imap_host,
                imap_port,
                imap_no_auth,
                imap_username,
                imap_password,
                imap_max_connections,
                imap_no_tls,
                imap_tls_cert_sha256,
                smtp_host,
                smtp_port,
                smtp_no_auth,
                smtp_username,
                smtp_password,
            };
            match provider.as_str() {
                "gmail" => add_gmail(&args).await?,
                "imap" | "imap-smtp" => add_imap(true, &args).await?,
                "smtp" => add_smtp_only(&args).await?,
                "outlook" => add_outlook().await?,
                "outlook-work" => add_outlook_work().await?,
                other => anyhow::bail!(
                    "Unknown provider '{other}'. Supported: gmail, imap, smtp, imap-smtp, outlook, outlook-work"
                ),
            }
        }
        Some(AccountsAction::Show { name }) => show_account(&name).await?,
        Some(AccountsAction::Test { name }) => test_account(&name, format).await?,
        Some(AccountsAction::Discover { email }) => discover_settings(&email, format).await?,
        Some(AccountsAction::Reauth { name }) => reauth_account(&name).await?,
        Some(AccountsAction::Repair { name }) => repair_account(&name, host).await?,
        Some(AccountsAction::Disable { name }) => {
            run_account_operation(disable_account_request(&name)).await?;
        }
        Some(AccountsAction::Remove {
            name,
            dry_run,
            yes,
            purge_local_data,
        }) => {
            remove_account(&name, dry_run, yes, purge_local_data).await?;
        }
        Some(AccountsAction::Addresses { op }) => addresses_dispatch(op, format).await?,
        Some(AccountsAction::Identity {
            key,
            color,
            tag,
            dry_run,
        }) => set_identity(&key, color, tag.as_deref(), dry_run).await?,
    }
    Ok(())
}

async fn addresses_dispatch(op: AddressesOp, format: Option<OutputFormat>) -> anyhow::Result<()> {
    match op {
        AddressesOp::List { account } => list_addresses(account.as_deref(), format).await,
        AddressesOp::Add {
            account,
            email,
            primary,
            dry_run,
        } => add_address(account.as_deref(), &email, primary, dry_run, format).await,
        AddressesOp::Remove {
            account,
            email,
            dry_run,
        } => remove_address(account.as_deref(), &email, dry_run, format).await,
        AddressesOp::SetPrimary { account, email } => {
            set_primary_address(account.as_deref(), &email, format).await
        }
    }
}

async fn resolve_account_id(name: Option<&str>) -> anyhow::Result<AccountId> {
    let mut client = client().await?;
    let summaries = match client.request(Request::ListAccounts).await? {
        Response::Ok {
            data: ResponseData::Accounts { accounts },
        } => accounts,
        Response::Error { message, kind, .. } => return Err(daemon_response_error(message, kind)),
        other => anyhow::bail!("Unexpected accounts response: {other:?}"),
    };

    let chosen: Option<AccountSummaryData> = match name {
        Some(needle) => summaries
            .into_iter()
            .find(|s| s.key.as_deref() == Some(needle) || s.name == needle || s.email == needle),
        None => summaries.into_iter().find(|s| s.is_default),
    };

    chosen.map(|s| s.account_id).ok_or_else(|| match name {
        Some(n) => anyhow::anyhow!("Account '{n}' not found"),
        None => anyhow::anyhow!(
            "No default account configured. Pass --account=<name> or set a default."
        ),
    })
}

async fn list_addresses(
    account_name: Option<&str>,
    format: Option<OutputFormat>,
) -> anyhow::Result<()> {
    let account_id = resolve_account_id(account_name).await?;
    let mut client = client().await?;
    let addresses = match client
        .request(Request::ListAccountAddresses { account_id })
        .await?
    {
        Response::Ok {
            data: ResponseData::AccountAddresses { addresses },
        } => addresses,
        Response::Error { message, kind, .. } => return Err(daemon_response_error(message, kind)),
        other => anyhow::bail!("Unexpected addresses response: {other:?}"),
    };
    render_addresses(&addresses, format)
}

fn render_addresses(
    addresses: &[AccountAddress],
    format: Option<OutputFormat>,
) -> anyhow::Result<()> {
    match resolve_format(format) {
        OutputFormat::Json => println!("{}", serde_json::to_string_pretty(addresses)?),
        OutputFormat::Jsonl => println!("{}", jsonl(addresses)?),
        OutputFormat::Csv => {
            println!("email,is_primary");
            for a in addresses {
                let email = a.email.replace('"', "\"\"");
                println!("\"{email}\",{}", a.is_primary);
            }
        }
        OutputFormat::Ids => {
            for a in addresses {
                println!("{}", a.email);
            }
        }
        OutputFormat::Table => {
            if addresses.is_empty() {
                println!("No addresses configured.");
                return Ok(());
            }
            println!("{:<48} PRIMARY", "EMAIL");
            println!("{}", "-".repeat(58));
            for a in addresses {
                let email: String = a.email.chars().take(48).collect();
                println!("{:<48} {}", email, if a.is_primary { "yes" } else { "no" });
            }
        }
    }
    Ok(())
}

async fn add_address(
    account_name: Option<&str>,
    email: &str,
    primary: bool,
    dry_run: bool,
    format: Option<OutputFormat>,
) -> anyhow::Result<()> {
    let account_id = resolve_account_id(account_name).await?;
    let request = Request::AddAccountAddress {
        account_id,
        email: email.to_string(),
        primary,
        dry_run,
    };
    let changes = address_change(request).await?;
    let marker = if primary { " (primary)" } else { "" };
    render_address_change(
        &format!("Added {email}{marker}."),
        email,
        changes,
        dry_run,
        format,
    )
}

async fn remove_address(
    account_name: Option<&str>,
    email: &str,
    dry_run: bool,
    format: Option<OutputFormat>,
) -> anyhow::Result<()> {
    let account_id = resolve_account_id(account_name).await?;
    let request = Request::RemoveAccountAddress {
        account_id,
        email: email.to_string(),
        dry_run,
    };
    let changes = address_change(request).await?;
    render_address_change(
        &format!("Removed {email}."),
        email,
        changes,
        dry_run,
        format,
    )
}

async fn set_primary_address(
    account_name: Option<&str>,
    email: &str,
    format: Option<OutputFormat>,
) -> anyhow::Result<()> {
    let account_id = resolve_account_id(account_name).await?;
    let request = Request::SetPrimaryAccountAddress {
        account_id,
        email: email.to_string(),
    };
    let changes = address_change(request).await?;
    render_address_change(
        &format!("Promoted {email} to primary."),
        email,
        changes,
        false,
        format,
    )
}

async fn address_change(request: Request) -> anyhow::Result<(u32, u32)> {
    let mut client = client().await?;
    match client.request(request).await? {
        Response::Ok {
            data:
                ResponseData::AccountAddressChanged {
                    to_outbound,
                    to_inbound,
                },
        } => Ok((to_outbound, to_inbound)),
        Response::Error { message, kind, .. } => Err(daemon_response_error(message, kind)),
        other => anyhow::bail!("Unexpected address response: {other:?}"),
    }
}

fn render_address_change(
    summary: &str,
    email: &str,
    (to_outbound, to_inbound): (u32, u32),
    dry_run: bool,
    format: Option<OutputFormat>,
) -> anyhow::Result<()> {
    match resolve_format(format) {
        OutputFormat::Json | OutputFormat::Jsonl => println!(
            "{}",
            serde_json::to_string(&serde_json::json!({
                "email": email,
                "dry_run": dry_run,
                "to_outbound": to_outbound,
                "to_inbound": to_inbound,
            }))?
        ),
        _ if dry_run => println!(
            "Dry run: nothing changed. {summary} Would reclassify stored mail: {to_outbound} now sent, {to_inbound} now received."
        ),
        _ => println!(
            "{summary} Stored mail reclassified: {to_outbound} now sent, {to_inbound} now received."
        ),
    }
    Ok(())
}

async fn client() -> anyhow::Result<IpcClient> {
    crate::server::ensure_daemon_running().await?;
    IpcClient::connect().await
}

async fn list_accounts(format: Option<OutputFormat>) -> anyhow::Result<()> {
    let mut summaries: Vec<AccountSummaryRow> = account_summaries()
        .await?
        .into_iter()
        .filter(|summary| summary.source != AccountSourceData::Runtime)
        .filter_map(AccountSummaryRow::configured)
        .collect();
    summaries.sort_by(|left, right| left.key.cmp(&right.key));

    match resolve_format(format) {
        OutputFormat::Json => {
            println!("{}", serde_json::to_string_pretty(&summaries)?);
        }
        OutputFormat::Jsonl => {
            println!("{}", jsonl(&summaries)?);
        }
        OutputFormat::Csv => {
            let mut writer = csv::Writer::from_writer(Vec::new());
            writer.write_record([
                "key", "name", "email", "sync", "send", "enabled", "tag", "color",
            ])?;
            for row in &summaries {
                let (tag, color) = identity_columns(row.identity.as_ref());
                writer.write_record([
                    row.key.as_str(),
                    row.name.as_str(),
                    row.email.as_str(),
                    row.sync.as_str(),
                    row.send.as_str(),
                    if row.enabled { "true" } else { "false" },
                    tag.as_str(),
                    color.as_str(),
                ])?;
            }
            println!("{}", String::from_utf8(writer.into_inner()?)?.trim_end());
        }
        OutputFormat::Ids => {
            for row in &summaries {
                println!("{}", row.key);
            }
        }
        OutputFormat::Table => {
            if summaries.is_empty() {
                println!("No accounts configured.");
                println!("Run: mxr accounts add gmail|imap|smtp|imap-smtp");
                return Ok(());
            }
            for row in &summaries {
                let (tag, color) = identity_columns(row.identity.as_ref());
                println!(
                    "  {} - {} <{}> [sync: {}, send: {}, {}] tag {tag}, colour {color}",
                    row.key,
                    row.name,
                    row.email,
                    row.sync,
                    row.send,
                    if row.enabled { "enabled" } else { "disabled" }
                );
            }
        }
    }
    Ok(())
}

#[derive(serde::Serialize)]
struct AccountSummaryRow {
    key: String,
    name: String,
    email: String,
    sync: String,
    send: String,
    enabled: bool,
    /// The id mail rows carry as `account_id`, so scripts can join the two.
    account_id: Option<AccountId>,
    identity: Option<AccountIdentityData>,
}

impl AccountSummaryRow {
    fn configured(summary: AccountSummaryData) -> Option<Self> {
        Some(Self {
            key: summary.key?,
            name: summary.name,
            email: summary.email,
            sync: summary.sync_kind.unwrap_or_else(|| "none".into()),
            send: summary.send_kind.unwrap_or_else(|| "none".into()),
            enabled: summary.enabled,
            account_id: Some(summary.account_id),
            identity: summary.identity,
        })
    }
}

async fn account_summaries() -> anyhow::Result<Vec<AccountSummaryData>> {
    let mut client = client().await?;
    match client.request(Request::ListAccounts).await? {
        Response::Ok {
            data: ResponseData::Accounts { accounts },
        } => Ok(accounts),
        Response::Error { message, kind, .. } => Err(daemon_response_error(message, kind)),
        other => anyhow::bail!("Unexpected accounts response: {other:?}"),
    }
}

fn identity_columns(identity: Option<&AccountIdentityData>) -> (String, String) {
    match identity {
        Some(identity) => (identity.tag.clone(), identity.color.to_string()),
        None => ("-".to_string(), "-".to_string()),
    }
}

/// Sets an account's colour and tag override. The daemon writes only those
/// two keys, and a dry run gets the same plan from it, so the preview is the
/// change that would be made.
async fn set_identity(
    key: &str,
    color: Option<mxr_core::AccountColor>,
    tag: Option<&str>,
    dry_run: bool,
) -> anyhow::Result<()> {
    if color.is_none() && tag.is_none() {
        anyhow::bail!("Pass --color, --tag or both.");
    }
    let tag = tag.map(mxr_core::parse_account_tag).transpose()?;
    run_account_operation(Request::SetAccountIdentity {
        key: key.to_string(),
        color,
        tag,
        dry_run,
    })
    .await
}

async fn show_account(name: &str) -> anyhow::Result<()> {
    let acct = find_account_config(name).await?;
    println!("Name:  {}", acct.name);
    println!("Email: {}", acct.email);
    println!("Enabled: {}", acct.enabled);
    println!("Sync:  {}", describe_sync_data(acct.sync.as_ref()));
    println!("Send:  {}", describe_send_data(acct.send.as_ref()));
    Ok(())
}

async fn test_account(name: &str, format: Option<OutputFormat>) -> anyhow::Result<()> {
    let account = find_account_config(name).await?;
    let mut client = client().await?;
    let result =
        request_account_operation(&mut client, Request::TestAccountConfig { account }).await?;
    let format = resolve_format(format);
    if matches!(format, OutputFormat::Json | OutputFormat::Jsonl) {
        print_json(&result, format)?;
        if !result.ok {
            anyhow::bail!(result.summary);
        }
        Ok(())
    } else {
        render_account_operation(result)
    }
}

async fn request_discovery(email: &str) -> anyhow::Result<AccountDiscoveryData> {
    let mut client = client().await?;
    match client
        .request(Request::DiscoverAccountSettings {
            email: email.to_string(),
        })
        .await?
    {
        Response::Ok {
            data: ResponseData::AccountDiscovery { discovery },
        } => Ok(discovery),
        Response::Error { message, kind, .. } => Err(daemon_response_error(message, kind)),
        other => anyhow::bail!("Unexpected account discovery response: {other:?}"),
    }
}

async fn discover_settings(email: &str, format: Option<OutputFormat>) -> anyhow::Result<()> {
    let discovery = request_discovery(email).await?;
    let format = resolve_format(format);
    if matches!(format, OutputFormat::Json | OutputFormat::Jsonl) {
        return print_json(&discovery, format);
    }
    println!(
        "Provider: {}",
        discovered_provider_label(discovery.provider)
    );
    for (label, server) in [("IMAP", &discovery.imap), ("SMTP", &discovery.smtp)] {
        if let Some(server) = server {
            println!(
                "{label}:     {}:{} ({}), username {}",
                server.host,
                server.port,
                tls_mode_label(server.tls_mode),
                server.username
            );
        }
    }
    println!("{}", discovery_next_step(discovery.provider, email));
    Ok(())
}

fn discovered_provider_label(provider: DiscoveredProviderData) -> &'static str {
    match provider {
        DiscoveredProviderData::Gmail => "Gmail or Google Workspace",
        DiscoveredProviderData::OutlookPersonal => "Outlook.com",
        DiscoveredProviderData::OutlookWork => "Microsoft 365",
        DiscoveredProviderData::Icloud => "iCloud Mail",
        DiscoveredProviderData::Fastmail => "Fastmail",
        DiscoveredProviderData::Imap => "IMAP and SMTP",
        DiscoveredProviderData::Unknown => "not found",
    }
}

fn tls_mode_label(mode: TlsMode) -> &'static str {
    match mode {
        TlsMode::Implicit => "TLS",
        TlsMode::Starttls => "STARTTLS",
        TlsMode::None => "no TLS",
    }
}

fn discovery_next_step(provider: DiscoveredProviderData, email: &str) -> String {
    match provider {
        DiscoveredProviderData::Gmail => format!("Next: mxr accounts add gmail --email {email}"),
        DiscoveredProviderData::OutlookPersonal => "Next: mxr accounts add outlook".into(),
        DiscoveredProviderData::OutlookWork => "Next: mxr accounts add outlook-work".into(),
        DiscoveredProviderData::Icloud
        | DiscoveredProviderData::Fastmail
        | DiscoveredProviderData::Imap => {
            format!("Next: mxr accounts add imap --email {email}")
        }
        DiscoveredProviderData::Unknown => {
            "Ask your email provider for its IMAP and SMTP server names, then run mxr accounts add imap.".into()
        }
    }
}

async fn account_configs() -> anyhow::Result<Vec<AccountConfigData>> {
    let mut client = client().await?;
    match client.request(Request::ListAccountsConfig).await? {
        Response::Ok {
            data: ResponseData::AccountsConfig { accounts },
        } => Ok(accounts),
        Response::Error { message, kind, .. } => Err(daemon_response_error(message, kind)),
        other => anyhow::bail!("Unexpected accounts response: {other:?}"),
    }
}

async fn find_account_config(name: &str) -> anyhow::Result<AccountConfigData> {
    account_configs()
        .await?
        .into_iter()
        .find(|account| account.key == name)
        .ok_or_else(|| anyhow::anyhow!("Account '{name}' not found"))
}

async fn run_account_operation(request: Request) -> anyhow::Result<()> {
    let mut client = client().await?;
    let result = request_account_operation(&mut client, request).await?;
    render_account_operation(result)
}

async fn request_account_operation(
    client: &mut IpcClient,
    request: Request,
) -> anyhow::Result<AccountOperationResult> {
    match client.request(request).await? {
        Response::Ok {
            data: ResponseData::AccountOperation { result },
        } => Ok(result),
        Response::Error { message, kind, .. } => Err(daemon_response_error(message, kind)),
        other => anyhow::bail!("Unexpected account operation response: {other:?}"),
    }
}

fn render_account_operation(result: AccountOperationResult) -> anyhow::Result<()> {
    println!("{}", result.summary);
    for step in [result.save, result.auth, result.sync, result.send]
        .into_iter()
        .flatten()
    {
        println!("  {} {}", if step.ok { "ok" } else { "error" }, step.detail);
    }
    if let Some(fingerprint) = &result.tls_cert_sha256 {
        println!("  IMAP server certificate SHA-256: {fingerprint}");
        println!(
            "  For a server with a self-signed certificate (a local bridge), set \
             tls_cert_sha256 = \"{fingerprint}\" on the account to trust only this certificate. \
             Leave it unset for a normally signed server: a pin stops working when the \
             certificate is renewed."
        );
    }
    if result.ok {
        return Ok(());
    }
    if result.saved {
        println!("The change is saved to config but was not fully applied to the running daemon.");
    }
    anyhow::bail!(result.summary)
}

/// Resolve the OAuth grant flow in the *client* process, where the TTY, SSH,
/// and display signals actually describe the user's environment. The daemon
/// runs the auth session in a detached task with no controlling terminal, so it
/// must never auto-detect — it would always see "no TTY" and pick the device
/// flow, which Google rejects for our Desktop OAuth client with
/// "invalid_client: Invalid client type". Sending a concrete flow keeps local
/// desktop users on the loopback (`Installed`) flow.
fn detect_auth_flow() -> AuthFlowData {
    match mxr_provider_gmail::auth::AuthFlow::auto_detect() {
        mxr_provider_gmail::auth::AuthFlow::Installed => AuthFlowData::Installed,
        mxr_provider_gmail::auth::AuthFlow::Device => AuthFlowData::Device,
    }
}

async fn authorize_and_save_account(
    account: AccountConfigData,
    reauthorize: bool,
) -> anyhow::Result<()> {
    let mut client = client().await?;
    let session = request_auth_session(
        &mut client,
        Request::StartAuthSession {
            account,
            reauthorize,
            flow: detect_auth_flow(),
            redirect_port: None,
        },
    )
    .await?;
    let authorized = wait_for_auth_session(&mut client, session).await?;
    let completed = request_auth_session(
        &mut client,
        Request::CompleteAuthSession {
            session_id: authorized.session_id,
            save_account: true,
            authorization: None,
        },
    )
    .await?;

    match completed.state {
        AuthSessionStateData::Authorized => {
            if let Some(message) = completed.message {
                println!("{message}");
            }
            println!("Account '{}' saved.", completed.account_key);
            if !reauthorize {
                print_first_sync_note();
            }
            Ok(())
        }
        AuthSessionStateData::Failed => anyhow::bail!(
            "authorization failed: {}",
            completed
                .error
                .unwrap_or_else(|| "unknown error".to_string())
        ),
        AuthSessionStateData::Cancelled => anyhow::bail!("authorization cancelled"),
        AuthSessionStateData::Starting | AuthSessionStateData::WaitingForUser => {
            anyhow::bail!("authorization did not complete")
        }
    }
}

async fn wait_for_auth_session(
    client: &mut IpcClient,
    mut session: AuthSessionData,
) -> anyhow::Result<AuthSessionData> {
    let mut printed_prompt: Option<String> = None;

    loop {
        print_auth_session_prompt(&session, &mut printed_prompt);
        match session.state {
            AuthSessionStateData::Authorized => return Ok(session),
            AuthSessionStateData::Failed => anyhow::bail!(
                "authorization failed: {}",
                session.error.unwrap_or_else(|| "unknown error".to_string())
            ),
            AuthSessionStateData::Cancelled => anyhow::bail!("authorization cancelled"),
            AuthSessionStateData::Starting | AuthSessionStateData::WaitingForUser => {}
        }

        let delay = session.poll_interval_secs.unwrap_or(2).clamp(1, 10);
        tokio::time::sleep(Duration::from_secs(delay)).await;
        session = request_auth_session(
            client,
            Request::GetAuthSession {
                session_id: session.session_id.clone(),
            },
        )
        .await?;
    }
}

fn print_auth_session_prompt(session: &AuthSessionData, printed_prompt: &mut Option<String>) {
    let prompt_key = format!(
        "{}|{}|{}",
        session.auth_url.as_deref().unwrap_or_default(),
        session.verification_uri.as_deref().unwrap_or_default(),
        session.user_code.as_deref().unwrap_or_default()
    );
    if prompt_key.trim_matches('|').is_empty() || printed_prompt.as_deref() == Some(&prompt_key) {
        return;
    }
    *printed_prompt = Some(prompt_key);

    if let Some(url) = session.auth_url.as_deref() {
        println!("Open this authorization URL: {url}");
        if open::that(url).is_ok() {
            println!("(Browser opened automatically)");
        }
    }
    if let (Some(uri), Some(code)) = (
        session.verification_uri.as_deref(),
        session.user_code.as_deref(),
    ) {
        println!("Go to {uri} and enter: {code}");
    }
    if let Some(message) = session.message.as_deref() {
        println!("{message}");
    }
}

async fn request_auth_session(
    client: &mut IpcClient,
    request: Request,
) -> anyhow::Result<AuthSessionData> {
    match client.request(request).await? {
        Response::Ok {
            data: ResponseData::AuthSession { session },
        } => Ok(session),
        Response::Error { message, kind, .. } => Err(daemon_response_error(message, kind)),
        other => anyhow::bail!("Unexpected auth session response: {other:?}"),
    }
}

/// Optional inputs for `mxr accounts add`. When `Some`, skip the corresponding
/// interactive prompt; when `None`, fall back to the wizard. Hardened so
/// scripts can drive the flow without a TTY.
pub(super) struct AddArgs {
    pub account_name: Option<String>,
    pub email: Option<String>,
    pub display_name: Option<String>,
    pub gmail_bundled: Option<bool>,
    pub gmail_client_id: Option<String>,
    pub gmail_client_secret: Option<String>,
    pub imap_host: Option<String>,
    pub imap_port: u16,
    pub imap_no_auth: bool,
    pub imap_username: Option<String>,
    pub imap_password: Option<String>,
    pub imap_max_connections: usize,
    pub imap_no_tls: bool,
    pub imap_tls_cert_sha256: Option<String>,
    pub smtp_host: Option<String>,
    pub smtp_port: u16,
    pub smtp_no_auth: bool,
    pub smtp_username: Option<String>,
    pub smtp_password: Option<String>,
}

fn or_prompt(value: Option<String>, msg: &str) -> anyhow::Result<String> {
    if let Some(v) = value {
        return Ok(v);
    }
    prompt(msg)
}

fn or_prompt_default(value: Option<String>, msg: &str, default: &str) -> anyhow::Result<String> {
    if let Some(v) = value {
        return Ok(v);
    }
    prompt_default(msg, default)
}

fn or_prompt_secret(value: Option<String>, env_var: &str, msg: &str) -> anyhow::Result<String> {
    if let Some(v) = value {
        return Ok(v);
    }
    if let Ok(v) = std::env::var(env_var) {
        if !v.is_empty() {
            return Ok(v);
        }
    }
    prompt_secret(msg)
}

async fn add_gmail(args: &AddArgs) -> anyhow::Result<()> {
    println!("Adding Gmail account\n");

    let custom_requested = args.gmail_bundled == Some(false)
        || args.gmail_client_id.is_some()
        || args.gmail_client_secret.is_some();
    let bundled = if custom_requested {
        false
    } else if args.gmail_bundled == Some(true) {
        if !gmail_bundled_credentials_available() {
            anyhow::bail!(missing_gmail_bundled_credentials_message());
        }
        true
    } else if gmail_bundled_credentials_available() {
        true
    } else if std::io::stdin().is_terminal() {
        print_missing_gmail_bundled_credentials_help();
        if !prompt_bool("Use your own Google OAuth credentials now", false)? {
            anyhow::bail!(
                "Gmail setup cancelled. Try `mxr demo` first, install the official release build, or rerun with `--gmail-bundled=false`."
            );
        }
        false
    } else {
        anyhow::bail!(missing_gmail_bundled_credentials_message());
    };

    let (credential_source, client_id, client_secret) = if bundled {
        (
            mxr_config::GmailCredentialSource::Bundled,
            String::new(),
            None,
        )
    } else {
        if args.gmail_client_id.is_none() {
            println!("Create your own keys while signed in to Google as this mailbox's account:");
            println!("  1. Open https://console.cloud.google.com/auth/overview/personal");
            println!("     Choose \"Desktop app\", accept the terms and select Continue.");
            println!("  2. Keep the Client ID and Client secret it shows you.");
            println!("  3. In the same project, enable the Gmail API:");
            println!("     https://console.cloud.google.com/apis/library/gmail.googleapis.com\n");
        }
        let id = or_prompt(args.gmail_client_id.clone(), "Client ID: ")?;
        let secret = or_prompt_secret(
            args.gmail_client_secret.clone(),
            "MXR_GMAIL_CLIENT_SECRET",
            "Client Secret: ",
        )?;
        (mxr_config::GmailCredentialSource::Custom, id, Some(secret))
    };

    let account_name = or_prompt(
        args.account_name.clone(),
        "\nAccount name (e.g. personal, work): ",
    )?;
    let email = or_prompt(args.email.clone(), "Gmail address: ")?;
    ensure_account_available(&account_name).await?;
    let token_ref = format!("mxr/{account_name}-gmail");

    let account = AccountConfigData {
        color: None,
        tag: None,
        key: account_name.clone(),
        name: account_name.clone(),
        email,
        enabled: true,
        sync: Some(AccountSyncConfigData::Gmail {
            credential_source: match credential_source {
                mxr_config::GmailCredentialSource::Bundled => GmailCredentialSourceData::Bundled,
                mxr_config::GmailCredentialSource::Custom => GmailCredentialSourceData::Custom,
            },
            client_id,
            client_secret,
            token_ref,
        }),
        send: Some(AccountSendConfigData::Gmail),
        is_default: false,
    };

    authorize_and_save_account(account, false).await?;
    Ok(())
}

fn gmail_bundled_credentials_available() -> bool {
    mxr_provider_gmail::auth::BUNDLED_CLIENT_ID.is_some()
        && mxr_provider_gmail::auth::BUNDLED_CLIENT_SECRET.is_some()
}

fn missing_gmail_bundled_credentials_message() -> &'static str {
    "This mxr build does not include one-click Gmail OAuth credentials. Install an official release build, run `mxr demo` to try mxr without your inbox, or rerun Gmail setup with `--gmail-bundled=false --gmail-client-id ...` and `MXR_GMAIL_CLIENT_SECRET`."
}

fn print_missing_gmail_bundled_credentials_help() {
    println!("This build cannot start one-click Gmail OAuth because it was built without the official mxr Gmail client.");
    println!("Fastest safe path: run `mxr demo` to try a full synthetic inbox first.");
    println!(
        "To connect Gmail from this build, use your own Google OAuth installed-app credentials."
    );
    println!();
}

async fn add_imap(include_smtp: bool, args: &AddArgs) -> anyhow::Result<()> {
    println!("Adding IMAP account\n");
    let account_name = or_prompt(args.account_name.clone(), "Account name: ")?;
    ensure_account_available(&account_name).await?;
    let display_name = or_prompt_default(args.display_name.clone(), "Display name", &account_name)?;
    let email = or_prompt(args.email.clone(), "Email address: ")?;

    let found = if args.imap_host.is_none() {
        discovered_servers(&email).await
    } else {
        None
    };
    let (found_imap, found_smtp) = found.unzip();

    let imap_host = match &found_imap {
        Some(server) => prompt_default("IMAP host", &server.host)?,
        None => or_prompt(args.imap_host.clone(), "IMAP host: ")?,
    };
    let found_imap = found_imap.filter(|server| server.host == imap_host);
    let imap_port_default = found_imap
        .as_ref()
        .map_or(args.imap_port, |server| server.port)
        .to_string();
    let imap_port = or_prompt_default(None, "IMAP port", &imap_port_default)?.parse::<u16>()?;
    mxr_provider_imap::transport::TransportMode::resolve(&imap_host, imap_port, !args.imap_no_tls)?;
    if let Some(pin) = &args.imap_tls_cert_sha256 {
        mxr_provider_imap::transport::CertFingerprint::parse(pin)?;
    }
    let imap_auth_required = if args.imap_no_auth {
        false
    } else if args.imap_username.is_some() || args.imap_password.is_some() {
        true
    } else {
        prompt_bool("IMAP requires authentication", true)?
    };
    let (imap_username, imap_password_ref, imap_password) = if imap_auth_required {
        let default_username = found_imap
            .as_ref()
            .map_or(email.as_str(), |server| server.username.as_str());
        let imap_username = or_prompt_default(
            args.imap_username.clone(),
            "IMAP username",
            default_username,
        )?;
        let imap_password = or_prompt_secret(
            args.imap_password.clone(),
            "MXR_IMAP_PASSWORD",
            "IMAP password: ",
        )?;
        let imap_password_ref = format!("mxr/{account_name}-imap");
        (imap_username, imap_password_ref, Some(imap_password))
    } else {
        (String::new(), String::new(), None)
    };

    let send = if include_smtp {
        let found_smtp = found_smtp.filter(|_| args.smtp_host.is_none());
        let smtp_host = match &found_smtp {
            Some(server) => prompt_default("SMTP host", &server.host)?,
            None => or_prompt(args.smtp_host.clone(), "SMTP host: ")?,
        };
        let found_smtp = found_smtp.filter(|server| server.host == smtp_host);
        let smtp_port_default = found_smtp
            .as_ref()
            .map_or(args.smtp_port, |server| server.port)
            .to_string();
        let smtp_port = or_prompt_default(None, "SMTP port", &smtp_port_default)?.parse::<u16>()?;
        let smtp_auth_required = if args.smtp_no_auth {
            false
        } else if args.smtp_username.is_some() || args.smtp_password.is_some() {
            true
        } else {
            prompt_bool("SMTP requires authentication", true)?
        };
        let (smtp_username, smtp_password_ref, smtp_password) = if smtp_auth_required {
            let default_username = found_smtp
                .as_ref()
                .map_or(email.as_str(), |server| server.username.as_str());
            let smtp_username = or_prompt_default(
                args.smtp_username.clone(),
                "SMTP username",
                default_username,
            )?;
            let smtp_password = or_prompt_secret(
                args.smtp_password.clone(),
                "MXR_SMTP_PASSWORD",
                "SMTP password: ",
            )?;
            let smtp_password_ref = format!("mxr/{account_name}-smtp");
            (smtp_username, smtp_password_ref, Some(smtp_password))
        } else {
            (String::new(), String::new(), None)
        };
        Some(AccountSendConfigData::Smtp {
            host: smtp_host,
            port: smtp_port,
            username: smtp_username,
            password_ref: smtp_password_ref,
            password: smtp_password,
            auth_required: smtp_auth_required,
            use_tls: true,
            tls_mode: found_smtp
                .filter(|server| server.port == smtp_port)
                .map(|server| server.tls_mode),
            tls_cert_sha256: None,
        })
    } else {
        None
    };

    let account = AccountConfigData {
        color: None,
        tag: None,
        key: account_name.clone(),
        name: display_name,
        email,
        enabled: true,
        sync: Some(AccountSyncConfigData::Imap {
            host: imap_host,
            port: imap_port,
            username: imap_username,
            password_ref: imap_password_ref,
            password: imap_password,
            auth_required: imap_auth_required,
            use_tls: !args.imap_no_tls,
            tls_mode: found_imap
                .filter(|server| server.port == imap_port && !args.imap_no_tls)
                .map(|server| server.tls_mode),
            max_connections: args.imap_max_connections.max(1),
            tls_cert_sha256: args.imap_tls_cert_sha256.clone(),
        }),
        send,
        is_default: false,
    };

    run_account_operation(Request::UpsertAccountConfig { account }).await?;
    println!("Account '{account_name}' saved.");
    print_first_sync_note();
    Ok(())
}

async fn discovered_servers(email: &str) -> Option<(DiscoveredServerData, DiscoveredServerData)> {
    println!("Looking up mail settings for {email}...");
    let discovery = match request_discovery(email).await {
        Ok(discovery) => discovery,
        Err(error) => {
            println!("Could not look them up: {error}\n");
            return None;
        }
    };
    let servers = discovery.imap.zip(discovery.smtp);
    if servers.is_some() {
        println!("Found them. Press Enter to accept each one.\n");
    } else {
        println!("None found. Your email provider's help pages list its IMAP and SMTP servers.\n");
    }
    servers
}

fn print_first_sync_note() {
    println!();
    println!("Your first sync happens in the background. Large mailboxes take longer.");
    println!("You can start using mxr while it finishes. Leave the daemon running.");
    println!("Check progress with `mxr sync --status`.");
}

async fn add_smtp_only(args: &AddArgs) -> anyhow::Result<()> {
    println!("Adding SMTP-only account\n");
    let account_name = or_prompt(args.account_name.clone(), "Account name: ")?;
    ensure_account_available(&account_name).await?;
    let display_name = or_prompt_default(args.display_name.clone(), "Display name", &account_name)?;
    let email = or_prompt(args.email.clone(), "Email address: ")?;
    let smtp_host = or_prompt(args.smtp_host.clone(), "SMTP host: ")?;
    let smtp_port_default = args.smtp_port.to_string();
    let smtp_port = or_prompt_default(None, "SMTP port", &smtp_port_default)?.parse::<u16>()?;
    let smtp_auth_required = if args.smtp_no_auth {
        false
    } else if args.smtp_username.is_some() || args.smtp_password.is_some() {
        true
    } else {
        prompt_bool("SMTP requires authentication", true)?
    };
    let (smtp_username, smtp_password_ref, smtp_password) = if smtp_auth_required {
        let smtp_username = or_prompt_default(args.smtp_username.clone(), "SMTP username", &email)?;
        let smtp_password = or_prompt_secret(
            args.smtp_password.clone(),
            "MXR_SMTP_PASSWORD",
            "SMTP password: ",
        )?;
        let smtp_password_ref = format!("mxr/{account_name}-smtp");
        (smtp_username, smtp_password_ref, Some(smtp_password))
    } else {
        (String::new(), String::new(), None)
    };

    let account = AccountConfigData {
        color: None,
        tag: None,
        key: account_name.clone(),
        name: display_name,
        email,
        enabled: true,
        sync: None,
        send: Some(AccountSendConfigData::Smtp {
            host: smtp_host,
            port: smtp_port,
            username: smtp_username,
            password_ref: smtp_password_ref,
            password: smtp_password,
            auth_required: smtp_auth_required,
            use_tls: true,
            tls_mode: None,
            tls_cert_sha256: None,
        }),
        is_default: false,
    };

    run_account_operation(Request::UpsertAccountConfig { account }).await?;
    println!("Account '{account_name}' saved.");
    Ok(())
}

async fn remove_account(
    name: &str,
    dry_run: bool,
    yes: bool,
    purge_local_data: bool,
) -> anyhow::Result<()> {
    if dry_run {
        return run_account_operation(remove_account_request(name, purge_local_data, true)).await;
    }

    if purge_local_data && !yes {
        run_account_operation(remove_account_request(name, true, true)).await?;
        if !prompt_bool(
            &format!("Permanently purge cached mail for '{name}'"),
            false,
        )? {
            anyhow::bail!("Aborted");
        }
    }

    run_account_operation(remove_account_request(name, purge_local_data, false)).await
}

async fn add_outlook() -> anyhow::Result<()> {
    add_outlook_inner(OutlookAccountKind::Personal).await
}

async fn add_outlook_work() -> anyhow::Result<()> {
    add_outlook_inner(OutlookAccountKind::Work).await
}

#[derive(Clone, Copy)]
enum OutlookAccountKind {
    Personal,
    Work,
}

async fn add_outlook_inner(kind: OutlookAccountKind) -> anyhow::Result<()> {
    let label = match kind {
        OutlookAccountKind::Personal => "Outlook (Personal)",
        OutlookAccountKind::Work => "Outlook (Work)",
    };
    println!("Adding {label} account (OAuth2 + IMAP + SMTP)\n");

    println!("Press Enter to use bundled Azure app credentials when available.");
    let client_id = prompt("Azure app client ID: ")?;
    let client_id = if client_id.trim().is_empty() {
        None
    } else {
        Some(client_id)
    };

    let account_name = prompt("\nAccount name (e.g. personal, work): ")?;
    ensure_account_available(&account_name).await?;
    let display_name = prompt_default("Display name", &account_name)?;
    let email = prompt("Microsoft email address: ")?;

    let token_ref = format!("mxr/{account_name}-outlook");
    let (sync, send) = match kind {
        OutlookAccountKind::Work => (
            Some(AccountSyncConfigData::OutlookWork {
                client_id: client_id.clone(),
                token_ref: token_ref.clone(),
            }),
            Some(AccountSendConfigData::OutlookWork {
                client_id: client_id.clone(),
                token_ref: token_ref.clone(),
            }),
        ),
        OutlookAccountKind::Personal => (
            Some(AccountSyncConfigData::OutlookPersonal {
                client_id: client_id.clone(),
                token_ref: token_ref.clone(),
            }),
            Some(AccountSendConfigData::OutlookPersonal {
                client_id,
                token_ref: token_ref.clone(),
            }),
        ),
    };

    let account = AccountConfigData {
        color: None,
        tag: None,
        key: account_name.clone(),
        name: display_name,
        email,
        enabled: true,
        sync,
        send,
        is_default: false,
    };

    authorize_and_save_account(account, false).await?;
    Ok(())
}

async fn reauth_account(name: &str) -> anyhow::Result<()> {
    authorize_and_save_account(find_account_config(name).await?, true).await
}

async fn repair_account(name: &str, host: &dyn crate::DaemonHost) -> anyhow::Result<()> {
    let mut account = host
        .account_configs()
        .map_err(anyhow::Error::msg)?
        .into_iter()
        .find(|account| account.key == name)
        .ok_or_else(|| anyhow::anyhow!("Account '{name}' not found"))?;

    let mut repairable = false;
    match &mut account.sync {
        Some(AccountSyncConfigData::Imap {
            username,
            password,
            auth_required,
            ..
        }) => {
            if *auth_required {
                *password = Some(prompt_secret(&format!("IMAP password for {username}: "))?);
                repairable = true;
            }
        }
        Some(AccountSyncConfigData::Jmap {
            username,
            password,
            bearer_token_ref,
            bearer_token,
            auth_required,
            ..
        }) => {
            if *auth_required {
                if bearer_token_ref
                    .as_deref()
                    .is_some_and(|token_ref| !token_ref.trim().is_empty())
                {
                    *bearer_token = Some(prompt_secret(&format!(
                        "JMAP bearer token for {username}: "
                    ))?);
                } else {
                    *password = Some(prompt_secret(&format!("JMAP password for {username}: "))?);
                }
                repairable = true;
            }
        }
        Some(AccountSyncConfigData::Pop3 {
            username,
            password,
            auth_required,
            ..
        }) if *auth_required => {
            *password = Some(prompt_secret(&format!("POP3 password for {username}: "))?);
            repairable = true;
        }
        _ => {}
    }

    if let Some(AccountSendConfigData::Smtp {
        username,
        password,
        auth_required,
        ..
    }) = &mut account.send
    {
        if *auth_required {
            *password = Some(prompt_secret(&format!("SMTP password for {username}: "))?);
            repairable = true;
        }
    }

    if !repairable {
        anyhow::bail!(
            "Account '{name}' has no password-backed IMAP/SMTP/JMAP/POP3 credentials to repair"
        );
    }

    match IpcClient::connect_to(&mxr_config::socket_path()).await {
        Ok(mut client) => {
            let result =
                request_account_operation(&mut client, Request::RepairAccountConfig { account })
                    .await?;
            render_account_operation(result)
        }
        Err(_) => render_account_operation(host.repair_account_config(account)),
    }
}

async fn ensure_account_available(name: &str) -> anyhow::Result<()> {
    if account_configs()
        .await?
        .iter()
        .any(|account| account.key == name)
    {
        anyhow::bail!("Account '{name}' already exists");
    }
    Ok(())
}

fn describe_sync_data(sync: Option<&AccountSyncConfigData>) -> &'static str {
    match sync {
        Some(AccountSyncConfigData::Gmail { .. }) => "gmail",
        Some(AccountSyncConfigData::Imap { .. }) => "imap",
        Some(AccountSyncConfigData::OutlookPersonal { .. }) => "outlook",
        Some(AccountSyncConfigData::OutlookWork { .. }) => "outlook-work",
        Some(AccountSyncConfigData::Jmap { .. }) => "jmap",
        Some(AccountSyncConfigData::Pop3 { .. }) => "pop3",
        Some(AccountSyncConfigData::Fake) => "fake",
        None => "none",
    }
}

fn describe_send_data(send: Option<&AccountSendConfigData>) -> &'static str {
    match send {
        Some(AccountSendConfigData::Gmail) => "gmail",
        Some(AccountSendConfigData::Jmap) => "jmap",
        Some(AccountSendConfigData::Smtp { .. }) => "smtp",
        Some(AccountSendConfigData::OutlookPersonal { .. }) => "outlook",
        Some(AccountSendConfigData::OutlookWork { .. }) => "outlook-work",
        Some(AccountSendConfigData::Fake) => "fake",
        None => "none",
    }
}

fn prompt(msg: &str) -> anyhow::Result<String> {
    use std::io::{self, Write};
    print!("{msg}");
    io::stdout().flush()?;
    let mut input = String::new();
    io::stdin().read_line(&mut input)?;
    Ok(input.trim().to_string())
}

fn prompt_default(msg: &str, default: &str) -> anyhow::Result<String> {
    let value = prompt(&format!("{msg} [{default}]: "))?;
    if value.is_empty() {
        Ok(default.to_string())
    } else {
        Ok(value)
    }
}

fn prompt_bool(msg: &str, default: bool) -> anyhow::Result<bool> {
    let default_label = if default { "Y/n" } else { "y/N" };
    let value = prompt(&format!("{msg}? [{default_label}]: "))?;
    if value.is_empty() {
        return Ok(default);
    }
    match value.trim().to_ascii_lowercase().as_str() {
        "y" | "yes" => Ok(true),
        "n" | "no" => Ok(false),
        _ => anyhow::bail!("Please answer yes or no."),
    }
}

fn prompt_secret(msg: &str) -> anyhow::Result<String> {
    prompt(msg)
}

fn disable_account_request(name: &str) -> mxr_protocol::Request {
    mxr_protocol::Request::DisableAccountConfig {
        key: name.to_string(),
    }
}

fn remove_account_request(
    name: &str,
    purge_local_data: bool,
    dry_run: bool,
) -> mxr_protocol::Request {
    mxr_protocol::Request::RemoveAccountConfig {
        key: name.to_string(),
        purge_local_data,
        dry_run,
    }
}
