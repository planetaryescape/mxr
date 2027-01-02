mod guided;
mod hosting;
mod proxy;
mod runner;
mod state;
mod supervisor;

pub(crate) async fn prepare_foreground() -> anyhow::Result<()> {
    hosting::prepare_foreground().await
}
pub(crate) fn record_foreground(
    public_origin: &str,
    listen: std::net::SocketAddr,
) -> anyhow::Result<()> {
    state::record_foreground(&state::Foreground {
        public_origin: public_origin.to_owned(),
        listen,
    })
}
pub(crate) async fn stop_daemon(confirm: bool) -> anyhow::Result<()> {
    hosting::stop_daemon(confirm).await
}
pub(crate) fn daemon_desired_stopped() -> anyhow::Result<bool> {
    Ok(mxr_config::hosting_daemon_desired_stopped()?)
}
pub(crate) fn mark_daemon_started() -> anyhow::Result<()> {
    let Some(mut config) = state::read()? else {
        return Ok(());
    };
    if config.daemon_enabled {
        return Ok(());
    }
    let _lock = state::lock()?;
    config = state::read()?.ok_or_else(|| anyhow::anyhow!("Hosting state changed"))?;
    config.daemon_enabled = true;
    state::write(&config)
}
pub(crate) fn normalize_public_origin(origin: &str) -> anyhow::Result<String> {
    hosting::normalize_origin(origin)
}

use crate::commands::daemon_response_error;
use crate::{
    cli::{ServeAction, ServeClientAction, ServeKeyAction, ServePairAction},
    ipc_client::IpcClient,
};
use mxr_core::RemoteCapability;
use mxr_protocol::{RemoteRequest, RemoteResponse, Request, Response, ResponseData};

pub async fn run(
    action: Option<ServeAction>,
    format: Option<crate::cli::OutputFormat>,
) -> anyhow::Result<()> {
    let format = crate::output::resolve_format(format);
    let action = action.unwrap_or(ServeAction::Status);
    match format {
        crate::cli::OutputFormat::Json | crate::cli::OutputFormat::Jsonl => {}
        crate::cli::OutputFormat::Table => return guided::run(action).await,
        crate::cli::OutputFormat::Csv | crate::cli::OutputFormat::Ids => {
            anyhow::bail!("mxr serve supports --format table, json or jsonl")
        }
    }
    let request = match action {
        ServeAction::Setup {
            public_origin,
            listen,
            dry_run,
            confirm,
        } => return hosting::setup(public_origin, listen, confirm && !dry_run, format).await,
        ServeAction::Start { dry_run, confirm } => {
            return hosting::start(confirm && !dry_run, format).await
        }
        ServeAction::Stop {
            all,
            dry_run,
            confirm,
        } => return hosting::stop(all, confirm && !dry_run, format).await,
        ServeAction::Supervised => return runner::supervised().await,
        ServeAction::Status => return hosting::status(format).await,
        ServeAction::Link => {
            let link = guided::sign_in_link().await?;
            return crate::output::print_json(
                &serde_json::json!({"url":link.url,"expires_at":link.expires_at}),
                format,
            );
        }
        ServeAction::Approve {
            request,
            dry_run,
            confirm,
        } => return answer(request, true, confirm && !dry_run, format).await,
        ServeAction::Reject {
            request,
            dry_run,
            confirm,
        } => return answer(request, false, confirm && !dry_run, format).await,
        ServeAction::Pair {
            action: ServePairAction::List,
        } => RemoteRequest::Pairings,
        ServeAction::Pair {
            action:
                ServePairAction::Approve {
                    request_id,
                    dry_run,
                    confirm,
                },
        } => RemoteRequest::ApprovePairing {
            request_id,
            dry_run: dry_run || !confirm,
        },
        ServeAction::Devices { action: None } => RemoteRequest::Clients,
        ServeAction::Devices {
            action:
                Some(ServeClientAction::Remove {
                    device,
                    dry_run,
                    confirm,
                }),
        } => {
            let device =
                device.ok_or_else(|| anyhow::anyhow!("Name the device: mxr serve devices"))?;
            let dry_run = dry_run || !confirm;
            let devices = guided::devices().await?;
            match guided::match_device(&devices, &device)? {
                Some(found)
                    if matches!(found.kind, guided::Kind::Browser | guided::Kind::Passkey) =>
                {
                    if !dry_run {
                        guided::end_access(found).await?;
                    }
                    let kind = if found.kind == guided::Kind::Browser {
                        "browser_session"
                    } else {
                        "passkey"
                    };
                    return crate::output::print_json(
                        &serde_json::json!({"dry_run":dry_run,"kind":kind,"id":found.id,"name":found.name}),
                        format,
                    );
                }
                found => RemoteRequest::RevokeClient {
                    client_id: found.map_or(device, |found| found.id.clone()),
                    dry_run,
                },
            }
        }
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
        } => RemoteRequest::GrantClient {
            client_id: grantable_id(device).await?,
            capabilities: grants(allow_send, allow_triage, allow_ai, allow_admin),
            dry_run: dry_run || !confirm,
        },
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
            let capabilities = key_access(read_only, no_send, no_triage, no_ai, allow_admin);
            RemoteRequest::CreateAccessKey { name, capabilities }
        }
        ServeAction::Key {
            action: ServeKeyAction::List,
        } => RemoteRequest::AccessKeys,
        ServeAction::Key {
            action:
                ServeKeyAction::Revoke {
                    key,
                    dry_run,
                    confirm,
                },
        } => RemoteRequest::RevokeClient {
            client_id: guided::find_key(&guided::devices().await?, &key)?
                .id
                .clone(),
            dry_run: dry_run || !confirm,
        },
    };
    match ask_host(request).await? {
        RemoteResponse::AccessKey { client, access_key } => {
            let sign_in_url = state::read()
                .ok()
                .flatten()
                .map(|cfg| format!("{}/api/v1/remote/browser-launch", cfg.public_origin));
            crate::output::print_json(
                &serde_json::json!({
                    "result": "AccessKey",
                    "client": client,
                    "access_key": access_key.expose(),
                    "sign_in_url": sign_in_url,
                }),
                format,
            )
        }
        response => crate::output::print_json(&ResponseData::RemoteAuthority { response }, format),
    }
}

async fn grantable_id(query: String) -> anyhow::Result<String> {
    let devices = guided::devices().await?;
    let Some(device) = guided::match_device(&devices, &query)? else {
        return Ok(query);
    };
    guided::ensure_grantable(device)?;
    Ok(device.id.clone())
}

fn grants(send: bool, triage: bool, ai: bool, admin: bool) -> Vec<RemoteCapability> {
    [
        (send, RemoteCapability::MailSend),
        (triage, RemoteCapability::MailTriage),
        (ai, RemoteCapability::MailAi),
        (admin, RemoteCapability::RemoteAdmin),
    ]
    .into_iter()
    .filter_map(|(wanted, capability)| wanted.then_some(capability))
    .collect()
}

fn key_access(
    read_only: bool,
    no_send: bool,
    no_triage: bool,
    no_ai: bool,
    admin: bool,
) -> Vec<RemoteCapability> {
    let mut capabilities = vec![RemoteCapability::MailRead];
    if !read_only {
        capabilities.extend(grants(!no_send, !no_triage, !no_ai, admin));
    }
    capabilities
}

async fn answer(
    request: Option<String>,
    approve: bool,
    confirm: bool,
    format: crate::cli::OutputFormat,
) -> anyhow::Result<()> {
    let waiting = guided::waiting().await?;
    let Some(query) = request else {
        anyhow::ensure!(
            !confirm,
            "Name the request to answer: its check code, name or id"
        );
        return crate::output::print_json(
            &serde_json::json!({"dry_run":true,"waiting":waiting}),
            format,
        );
    };
    let found = guided::find_waiting(&waiting, &query, !confirm)?;
    if confirm {
        guided::settle(found, approve).await?;
    }
    crate::output::print_json(
        &serde_json::json!({"dry_run":!confirm,"action":if approve {"approve"} else {"reject"},"request":found}),
        format,
    )
}

async fn ask_host(request: RemoteRequest) -> anyhow::Result<RemoteResponse> {
    let mut client = IpcClient::connect_to(&mxr_config::socket_path())
        .await
        .map_err(|error| match state::read() {
            Ok(Some(_)) => crate::cli_error::CliError::daemon_unavailable(
                "mxr is not running on this computer. Start it: mxr serve start",
            ),
            _ => error,
        })?;
    match client.request(Request::GetStatus).await? {
        Response::Ok {
            data:
                mxr_protocol::ResponseData::Status {
                    protocol_version, ..
                },
        } if protocol_version == mxr_protocol::IPC_PROTOCOL_VERSION => {}
        Response::Ok {
            data:
                mxr_protocol::ResponseData::Status {
                    protocol_version, ..
                },
        } => {
            anyhow::bail!("Local pairing authority requires IPC protocol {}; local daemon uses {protocol_version}. Upgrade mxr and restart the local daemon.", mxr_protocol::IPC_PROTOCOL_VERSION);
        }
        Response::Error { message, kind, .. } => {
            return Err(daemon_response_error(
                format!("Cannot inspect local daemon compatibility: {message}"),
                kind,
            ));
        }
        _ => anyhow::bail!(
            "Local daemon did not report its protocol; upgrade mxr and restart the local daemon"
        ),
    }
    match client.request(Request::RemoteAuthority { request }).await? {
        Response::Ok {
            data: ResponseData::RemoteAuthority { response },
        } => Ok(response),
        Response::Ok { .. } => anyhow::bail!("Unexpected response from the local daemon"),
        Response::Error {
            message,
            code,
            kind,
            ..
        } => Err(daemon_response_error(
            format!("Local pairing authority failed ({code}): {message}"),
            kind,
        )),
    }
}
