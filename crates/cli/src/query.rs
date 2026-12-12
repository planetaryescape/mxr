use crate::cli::{Command, CountArgs, SearchArgs};
use crate::commands;
use crate::ipc_client::IpcClient;
use clap::Parser;
use mxr_client::DaemonIdentity;
use mxr_protocol::{ClientKind, Request};
use std::path::PathBuf;
use std::time::Duration;

pub async fn running_client(runtime: PathBuf) -> Option<IpcClient> {
    let target = crate::server::selected_daemon_target().ok()?;
    if target.is_remote() || !mxr_client::daemon_autostart_enabled() {
        return None;
    }
    let connection = tokio::time::timeout(Duration::from_secs(5), async {
        let mut conn = target.connect(ClientKind::Cli).await.ok()?;
        let response = conn.request(Request::GetDaemonIdentity).await.ok()?;
        let identity = DaemonIdentity::from_response(response)?;
        if !identity.matches_protocol_and_version()
            || identity.daemon_build_id? != mxr_client::daemon_build_id_for(runtime)
        {
            return None;
        }
        Some(conn)
    })
    .await
    .ok()??;
    IpcClient::from_connection(connection).await.ok()
}

pub async fn execute(client: IpcClient, command: Command) -> anyhow::Result<()> {
    match command {
        Command::Search(args) => commands::search::run(client, args).await,
        Command::Count(args) => commands::count::run(client, args).await,
        _ => anyhow::bail!("Expected a search or count command"),
    }
}

pub fn parse(args: &[String]) -> Option<Command> {
    match args.first()?.as_str() {
        "search" => SearchArgs::try_parse_from(args).ok().map(Command::Search),
        "count" => CountArgs::try_parse_from(args).ok().map(Command::Count),
        _ => None,
    }
}
