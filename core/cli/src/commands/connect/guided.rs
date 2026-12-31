use super::{
    adopt, cancel_pending, claim, default_name, forget_previewed, gateway_health, new_request,
    parse_address, read, requested_capabilities, send_request, session_state, update, use_local,
    validate_client_name, withdraw, ConnectCommand, Health,
};
use crate::commands::remote_words::{access, ask, can_ask, check_code, host_name, time_left};
use crate::output::terminal_text;
use mxr_config::connection_state::{ConnectionState, PendingConnection};
use mxr_core::RemoteCapability;
use mxr_sdk::{
    remote_connection::{may_have_arrived, retry_cleanup},
    ClientError,
};
use std::{io::Write, time::Duration};

const POLL_EVERY: Duration = Duration::from_secs(3);
const FIRST_PROTOCOL_WITH_SERVE_APPROVE: u32 = 42;
const NOT_CONFIRMED: &str = "Nothing changed. To go ahead, run it again with --confirm.";

pub(super) async fn run(command: ConnectCommand) -> anyhow::Result<()> {
    if command.status {
        return show_status(command.dry_run).await;
    }
    if command.cancel_pairing {
        return cancel(&command).await;
    }
    if command.forget_cleanup {
        return forget(&command).await;
    }
    if let Some(address) = super::address_override() {
        anyhow::bail!("MXR_DAEMON_ADDR is set to {address}, and it overrides the mailbox chosen here. Unset it, then run mxr connect again");
    }
    if command.local {
        return local(&command).await;
    }
    connect(command).await
}

fn approved(command: &ConnectCommand, question: &str, default: bool) -> anyhow::Result<bool> {
    if command.confirm {
        return Ok(true);
    }
    if command.dry_run || !can_ask() {
        println!("{NOT_CONFIRMED}");
        return Ok(false);
    }
    if ask(question, default)? {
        return Ok(true);
    }
    println!("Nothing changed.");
    Ok(false)
}

async fn show_status(offline: bool) -> anyhow::Result<()> {
    if !offline {
        retry_cleanup().await?;
    }
    let state = read().await?;
    if let Some(address) = super::address_override() {
        println!("MXR_DAEMON_ADDR is set, so mxr uses {address} and ignores the saved mailbox.");
        println!();
    }
    match &state.selected {
        Some(saved) => {
            let host = host_name(&saved.origin);
            println!("Mail comes from {host}");
            println!("  Access   {}", access(&saved.capabilities));
            let session = if offline {
                "not_inspected"
            } else {
                session_state(saved).await
            };
            if !offline {
                let words = match session {
                    "connected" => "Connected".to_owned(),
                    "access_ended" => format!(
                        "Signed out. {host} no longer accepts this computer: it was removed there, or its access ran out"
                    ),
                    "host_not_ready" => {
                        format!("{host} answers, but its mail is not ready. On it, run: mxr serve status")
                    }
                    "unreachable" => format!(
                        "Cannot reach {host}. It may be off or asleep, or this computer may be offline or signed out of Tailscale"
                    ),
                    _ => format!("{host} answers, but does not match the saved mailbox"),
                };
                println!("  Now      {words}");
            }
            println!();
            if session == "access_ended" {
                println!("To ask for access again:                mxr connect {host}");
            }
            println!("To go back to this computer's own mail: mxr connect --local");
        }
        None => {
            println!("This computer uses its own mail.");
            println!();
            println!("To use the mail on another computer: mxr connect <its address>");
        }
    }
    if let Some(pending) = &state.pending_pairing {
        println!();
        println!(
            "A request to {} is open. Finish it: mxr connect. Drop it: mxr connect --cancel-pairing",
            host_name(&pending.origin)
        );
    }
    show_leftovers(&state);
    Ok(())
}

fn show_leftovers(state: &ConnectionState) {
    let mut hosts: Vec<&str> = state
        .cleanup
        .iter()
        .map(|entry| host_name(&entry.origin))
        .chain(
            state
                .retired_pairings
                .iter()
                .map(|entry| host_name(&entry.origin)),
        )
        .collect();
    hosts.sort_unstable();
    hosts.dedup();
    if hosts.is_empty() {
        return;
    }
    println!();
    println!(
        "Still telling {} that this computer has left. mxr keeps trying by itself.",
        hosts.join(", ")
    );
    println!("If that host is gone for good: mxr connect --forget-cleanup");
}

async fn cancel(command: &ConnectCommand) -> anyhow::Result<()> {
    let snapshot = read().await?;
    let Some(pending) = snapshot.pending_pairing.clone() else {
        println!("No request is open.");
        return Ok(());
    };
    let host = host_name(&pending.origin).to_owned();
    println!("This drops the open request to {host}. The mailbox in use does not change.");
    if !approved(command, "Drop it?", true)? {
        return Ok(());
    }
    update(Some(snapshot.generation), move |state| {
        cancel_pending(state, Some(&pending))
    })
    .await?;
    retry_cleanup().await?;
    println!("Dropped the request to {host}.");
    Ok(())
}

async fn forget(command: &ConnectCommand) -> anyhow::Result<()> {
    let snapshot = read().await?;
    if snapshot.cleanup.is_empty() && snapshot.retired_pairings.is_empty() {
        println!("There is nothing to forget.");
        return Ok(());
    }
    show_leftovers(&snapshot);
    println!("Forgetting stops the retries. If the host still runs, remove this computer there: mxr serve devices");
    if !approved(command, "Forget them?", false)? {
        return Ok(());
    }
    update(Some(snapshot.generation), move |state| {
        forget_previewed(state, &snapshot);
        Ok(())
    })
    .await?;
    println!("Forgotten.");
    Ok(())
}

async fn local(command: &ConnectCommand) -> anyhow::Result<()> {
    let snapshot = read().await?;
    let Some(saved) = &snapshot.selected else {
        if snapshot.pending_pairing.is_none() {
            println!("This computer already uses its own mail.");
            return Ok(());
        }
        return cancel(command).await;
    };
    let host = host_name(&saved.origin).to_owned();
    println!("This signs this computer out of {host} and goes back to its own mail.");
    println!("Mail on {host} stays as it is.");
    if !approved(command, "Go ahead?", true)? {
        return Ok(());
    }
    let left = use_local(snapshot.generation).await?;
    println!("Done. This computer uses its own mail.");
    if left > 0 {
        show_leftovers(&read().await?);
    }
    Ok(())
}

async fn connect(command: ConnectCommand) -> anyhow::Result<()> {
    let snapshot = read().await?;
    let origin = match (&command.url, &snapshot.pending_pairing, &snapshot.selected) {
        (Some(url), _, _) => parse_address(url)?,
        (None, Some(pending), _) => pending.origin.clone(),
        (None, None, Some(_)) => return show_status(command.dry_run).await,
        (None, None, None) => ask_address()?,
    };
    let host = host_name(&origin).to_owned();
    let asked = command.allow_send || command.allow_triage || command.allow_ai;
    let wanted = requested_capabilities(&command);

    if let Some(saved) = snapshot.selected.as_ref().filter(|saved| {
        saved.origin == origin
            && !command.restart_pairing
            && snapshot.pending_pairing.is_none()
            && (!asked
                || wanted
                    .iter()
                    .all(|grant| saved.capabilities.contains(grant)))
    }) {
        match session_state(saved).await {
            "connected" => {
                println!(
                    "Already connected to {host}. {}.",
                    access(&saved.capabilities)
                );
                return Ok(());
            }
            "access_ended" => println!("{host} signed this computer out. Asking to join again."),
            "host_not_ready" => anyhow::bail!(
                "{host} answers, but its mail is not ready. This computer keeps its access. On {host}, run: mxr serve status"
            ),
            "unreachable" => anyhow::bail!(
                "Cannot reach {host}. This computer keeps its access, so there is no need to connect again. {host} may be off or asleep, or this computer may be offline or signed out of Tailscale"
            ),
            _ => {}
        }
    }
    let host_protocol = check_host(&origin).await?;

    let open = snapshot.pending_pairing.clone().filter(|pending| {
        pending.origin == origin
            && !command.restart_pairing
            && (!asked || pending.capabilities == wanted)
    });
    let capabilities = match &open {
        Some(pending) => pending.capabilities.clone(),
        None if asked || command.confirm || !can_ask() => wanted,
        None => ask_access(&host)?,
    };
    if command.dry_run || (!command.confirm && !can_ask()) {
        println!("This asks {host} to let this computer in.");
        println!("  Access   {}", access(&capabilities));
        println!("{NOT_CONFIRMED}");
        return Ok(());
    }
    if let Some(saved) = snapshot.selected.as_ref().filter(|s| s.origin != origin) {
        let old = host_name(&saved.origin);
        println!("{old} stays in use until {host} lets this computer in. Then {host} replaces it.");
        if !approved(&command, "Switch?", true)? {
            return Ok(());
        }
    }
    let name = command.name.clone().unwrap_or_else(default_name);
    validate_client_name(&name)?;
    let mut resumed = open.is_some();
    let mut pending = match open {
        Some(pending) => pending,
        None => open_request(&snapshot, origin.clone(), capabilities, name).await?,
    };
    if let Some(request_id) = pending.request_id.clone() {
        match claim(&pending, request_id).await {
            Ok(client) => return finish(pending, client, snapshot.generation).await,
            Err(error) if refusal(&error).is_some_and(is_over) => {
                println!("The earlier request is over. Sending a new one.");
                pending =
                    open_request(&snapshot, origin, pending.capabilities, pending.name).await?;
                resumed = false;
            }
            Err(_) => {}
        }
    }
    let pairing = send_request(&pending, resumed, snapshot.generation).await?;
    pending.request_id = Some(pairing.request_id.clone());

    println!();
    println!("  Check code   {}", check_code(&pairing.challenge));
    println!("  Access       {}", access(&pairing.capabilities));
    println!();
    if host_protocol.is_some_and(|protocol| protocol < FIRST_PROTOCOL_WITH_SERVE_APPROVE) {
        println!(
            "{host} has an older mxr. On it, run:  mxr serve pair approve {}",
            pairing.request_id
        );
        println!("Then run it again with --confirm.");
    } else {
        println!("On {host}, run:  mxr serve approve");
    }
    println!(
        "Approve only if it shows \"{}\" and this same code.",
        terminal_text(&pairing.name)
    );
    println!();
    wait(pending, pairing.request_id, pairing.expires_at, &snapshot).await
}

fn ask_address() -> anyhow::Result<String> {
    anyhow::ensure!(
        can_ask(),
        "Give the host's address: mxr connect studio.example.ts.net. On the host, `mxr serve` shows it"
    );
    let typed = inquire::Text::new("Address of the computer that has your mail:")
        .with_help_message("On that computer, `mxr serve` shows it")
        .prompt()?;
    parse_address(&typed)
}

fn ask_access(host: &str) -> anyhow::Result<Vec<RemoteCapability>> {
    let full = "Everything: read, send, organize, summaries and writing help";
    println!("{host} answers.");
    let chosen = inquire::Select::new(
        "What should this computer be able to do?",
        vec![full, "Read only"],
    )
    .prompt()?;
    Ok(if chosen == full {
        vec![
            RemoteCapability::MailRead,
            RemoteCapability::MailSend,
            RemoteCapability::MailTriage,
            RemoteCapability::MailAi,
        ]
    } else {
        vec![RemoteCapability::MailRead]
    })
}

async fn check_host(origin: &str) -> anyhow::Result<Option<u32>> {
    let host = host_name(origin);
    let health = gateway_health(origin)
        .await
        .map_err(|_| {
            anyhow::anyhow!("Cannot reach {host}, so nothing was sent.\n  - Compare the address with the one `mxr serve` shows on that computer.\n  - Check that it is on and awake.\n  - Check that both computers are signed in to the same Tailscale network: tailscale status")
        })?;
    let body = match health {
        Health::Gateway(body) => body,
        Health::NotReady => anyhow::bail!(
            "{host} answers, but its mail is not ready, so nothing was sent. On that computer, run: mxr serve status"
        ),
        Health::Other => anyhow::bail!(
            "{host} answers, but not as an mxr host. Compare the address, port included, with the one `mxr serve` shows on that computer"
        ),
    };
    let version = |key: &str| {
        body[key]
            .as_u64()
            .and_then(|value| u32::try_from(value).ok())
    };
    let protocol = version("protocol_version");
    if let Some(protocol) = protocol {
        anyhow::ensure!(
            mxr_protocol::is_ipc_protocol_compatible(
                mxr_protocol::IPC_PROTOCOL_VERSION,
                mxr_protocol::MIN_COMPATIBLE_IPC_PROTOCOL_VERSION,
                protocol,
                version("min_protocol_version").unwrap_or(protocol),
            ),
            "{host} runs a version of mxr that this one cannot talk to. Update mxr on the older of the two, then try again"
        );
    }
    Ok(protocol)
}

async fn open_request(
    snapshot: &ConnectionState,
    origin: String,
    capabilities: Vec<RemoteCapability>,
    name: String,
) -> anyhow::Result<PendingConnection> {
    let request = new_request(origin, capabilities, name)?;
    let saved = request.clone();
    let seen = snapshot.pending_pairing.clone();
    let replaced = update(Some(snapshot.generation), move |state| {
        let secret = |pending: &Option<PendingConnection>| {
            pending
                .as_ref()
                .map(|one| one.cleanup_secret.expose().to_owned())
        };
        if secret(&state.pending_pairing) != secret(&seen) {
            return Err(std::io::Error::other(
                "Another mxr connect on this computer sent a request a moment ago, so this one sent nothing. Finish that one, or run this again",
            ));
        }
        let replaced = state.pending_pairing.as_ref().map(|old| old.origin.clone());
        withdraw(state);
        state.pending_pairing = Some(saved);
        Ok(replaced)
    })
    .await?;
    if let Some(old) = replaced.filter(|old| *old != request.origin) {
        println!("Dropped the earlier request to {}.", host_name(&old));
    }
    Ok(request)
}

pub(super) fn refusal(error: &ClientError) -> Option<&str> {
    match error {
        ClientError::Daemon { code, .. } => Some(code),
        _ => None,
    }
}

fn no_answer(error: &ClientError) -> bool {
    may_have_arrived(error) || super::nothing_was_sent(error)
}

pub(super) fn is_over(code: &str) -> bool {
    matches!(
        code,
        mxr_protocol::PAIRING_CLOSED_CODE | mxr_protocol::PAIRING_EXPIRED_CODE
    )
}

fn waiting_line(text: &str) {
    if can_ask() {
        print!("\r\x1b[2K{text}");
        let _ = std::io::stdout().flush();
    }
}

fn open_for(expires_at: i64) -> Option<String> {
    (expires_at > chrono::Utc::now().timestamp()).then(|| time_left(expires_at))
}

async fn wait(
    pending: PendingConnection,
    request_id: String,
    expires_at: i64,
    snapshot: &ConnectionState,
) -> anyhow::Result<()> {
    let host = host_name(&pending.origin).to_owned();
    if !can_ask() {
        println!("Waiting for approval.");
    }
    let mut reached = true;
    loop {
        waiting_line(&if reached {
            match open_for(expires_at) {
                Some(left) => format!("Waiting for approval. {left} left. Ctrl-C stops waiting."),
                None => "Waiting for approval. Ctrl-C stops waiting.".into(),
            }
        } else {
            format!("{host} does not answer. Still trying. Ctrl-C stops waiting.")
        });
        let next_answer = async {
            tokio::time::sleep(POLL_EVERY).await;
            claim(&pending, request_id.clone()).await
        };
        let answer = tokio::select! {
            answer = next_answer => answer,
            _ = tokio::signal::ctrl_c() => {
                waiting_line("");
                match open_for(expires_at) {
                    Some(left) => println!("Stopped waiting. The request stays open for {left}."),
                    None => println!("Stopped waiting."),
                }
                println!("To finish: mxr connect. To drop it: mxr connect --cancel-pairing");
                return Ok(());
            }
        };
        let error = match answer {
            Ok(client) => {
                waiting_line("");
                return finish(pending, client, snapshot.generation).await;
            }
            Err(error) => error,
        };
        let still_open = refusal(&error) == Some(mxr_protocol::PAIRING_WAITING_CODE);
        let late = !still_open
            && chrono::Utc::now().timestamp() > expires_at + POLL_EVERY.as_secs() as i64;
        reached = !no_answer(&error);
        if late && !reached {
            waiting_line("");
            anyhow::bail!("Lost touch with {host} before it answered. It may have let this computer in. To find out: mxr connect");
        }
        let ended = if refusal(&error) == Some(mxr_protocol::PAIRING_CLOSED_CODE) {
            Some(format!("{host} declined this request"))
        } else if late || refusal(&error) == Some(mxr_protocol::PAIRING_EXPIRED_CODE) {
            Some(format!("Nobody approved this request on {host} in time"))
        } else {
            None
        };
        if let Some(reason) = ended {
            waiting_line("");
            let cleanup = pending.cleanup_secret.clone();
            update(Some(snapshot.generation), move |state| {
                super::ensure_pending_matches(state, &cleanup)?;
                state.pending_pairing = None;
                Ok(())
            })
            .await?;
            anyhow::bail!("{reason}. To ask again: mxr connect {host}");
        }
    }
}

async fn finish(
    pending: PendingConnection,
    client: mxr_core::RegisteredClient,
    generation: u64,
) -> anyhow::Result<()> {
    let adopted = adopt(pending, client, generation).await?;
    println!(
        "Connected. Mail on this computer now comes from {}.",
        host_name(&adopted.origin)
    );
    println!("  Access   {}", access(&adopted.capabilities));
    println!();
    println!("Open your mail: mxr");
    println!("In a browser:   mxr web");
    if adopted.cleanup_left > 0 {
        show_leftovers(&read().await?);
    }
    Ok(())
}
