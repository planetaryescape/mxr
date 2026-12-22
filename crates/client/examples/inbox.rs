//! A small mail client: list unread inbox mail, read a message, archive it and undo that.
//!
//! ```text
//! cargo run -p mxr-client --example inbox -- list
//! cargo run -p mxr-client --example inbox -- read <message-id>
//! cargo run -p mxr-client --example inbox -- archive <message-id> [--yes]
//! cargo run -p mxr-client --example inbox -- undo <id>
//! cargo run -p mxr-client --example inbox -- watch
//! ```
//!
//! It uses the daemon your mxr configuration selects. Set `MXR_SOCKET_PATH`
//! to use another one.

use mxr_client::types::MessageId;
use mxr_client::{ops, ArchiveJournal, ConnectionState, Error, Event, Mxr};
use std::process::ExitCode;

const UNREAD: &str = "is:inbox is:unread";
const USAGE: &str =
    "usage: inbox list | read <message-id> | archive <message-id> [--yes] | undo <id> | watch";

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

async fn run() -> Result<(), Box<dyn std::error::Error>> {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let mxr = Mxr::connect().await.map_err(explain)?;
    match arguments[..] {
        ["list"] => list(&mxr).await?,
        ["read", id] => read(&mxr, id.parse()?).await?,
        ["archive", id] => archive(&mxr, id.parse()?, false).await?,
        ["archive", id, "--yes"] => archive(&mxr, id.parse()?, true).await?,
        ["undo", id] => mxr.call(ops::UndoMutation::new(id)).await?,
        ["watch"] => watch(&mxr).await,
        _ => return Err(USAGE.into()),
    }
    Ok(())
}

fn explain(error: Error) -> String {
    match error {
        Error::Unavailable { message } => format!("mxr is not running: {message}"),
        Error::Incompatible { message } => format!("update mxr or this app: {message}"),
        other => other.to_string(),
    }
}

async fn list(mxr: &Mxr) -> Result<(), Error> {
    let unread = mxr.call(ops::Count::new(UNREAD)).await?;
    let found = mxr.call(ops::Search::new(UNREAD).limit(20)).await?;
    let message_ids = found
        .results
        .into_iter()
        .map(|result| result.message_id)
        .collect();
    for mail in mxr.call(ops::ListEnvelopesByIds::new(message_ids)).await? {
        println!("{}  {}  {}", mail.id, mail.from.email, mail.subject);
    }
    println!("{unread} unread");
    Ok(())
}

async fn read(mxr: &Mxr, message_id: MessageId) -> Result<(), Error> {
    let mail = mxr.call(ops::GetEnvelope::new(message_id.clone())).await?;
    let body = mxr.call(ops::GetBody::new(message_id)).await?;
    println!("From: {}\nSubject: {}\n", mail.from.email, mail.subject);
    println!(
        "{}",
        body.text_plain.as_deref().unwrap_or("(no plain text)")
    );
    Ok(())
}

async fn archive(
    mxr: &Mxr,
    message_id: MessageId,
    confirmed: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let journal = ArchiveJournal::new(&std::env::temp_dir().join("mxr-inbox-example"))?;
    let preview = mxr.preview_archive(&journal, vec![message_id]).await?;
    println!("{} message(s) will leave the inbox", preview.items.len());
    if !confirmed {
        println!("add --yes to archive");
        return Ok(());
    }
    let operation_id = preview.identity.operation_id.clone();
    mxr.submit_archive(&journal, &operation_id).await?;
    let done = mxr.wait_for_archive(preview.identity).await?;
    for item in &done.items {
        println!("{} {:?}", item.message_id, item.state);
    }
    if done.undo_available {
        println!("to undo: inbox undo {}", done.mutation_id);
    }
    Ok(())
}

async fn watch(mxr: &Mxr) {
    let mut events = mxr.events();
    println!("waiting for changes; press Ctrl-C to stop");
    while let Some(event) = events.next().await {
        match event {
            Event::Daemon(event) => println!("{event:?}"),
            Event::Connection(ConnectionState::Reconnecting { reason, .. }) => {
                println!("offline: {reason}");
            }
            Event::Connection(ConnectionState::Connected) => println!("online again"),
            Event::Lagged(missed) => println!("missed {missed} events; read your views again"),
            _ => {}
        }
    }
}
