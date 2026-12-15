//! Loopback RFC 1939 POP3 server backed by `ShadowMailboxStore`.

use crate::mailbox::ShadowMailboxStore;
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;

/// Protocol counters tracked by the loopback POP3 server.
#[derive(Debug, Default)]
pub struct Pop3Counters {
    pub uidl_calls: AtomicUsize,
    pub retr_calls: AtomicUsize,
    pub dele_commits: AtomicUsize,
}

/// Handle to a running loopback POP3 server.
pub struct Pop3ServerHandle {
    pub port: u16,
    pub store: ShadowMailboxStore,
    counters: Arc<Pop3Counters>,
    task: JoinHandle<()>,
}

impl Pop3ServerHandle {
    pub async fn start(store: ShadowMailboxStore) -> std::io::Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let port = listener.local_addr()?.port();
        let shared = store.clone();
        let counters = Arc::new(Pop3Counters::default());
        let shared_counters = Arc::clone(&counters);
        let task = tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let conn_store = shared.clone();
                let conn_counters = Arc::clone(&shared_counters);
                tokio::spawn(async move {
                    let _ = handle_pop3_client(stream, conn_store, conn_counters).await;
                });
            }
        });
        Ok(Self {
            port,
            store,
            counters,
            task,
        })
    }

    pub fn uidl_calls(&self) -> usize {
        self.counters.uidl_calls.load(Ordering::SeqCst)
    }

    pub fn retr_calls(&self) -> usize {
        self.counters.retr_calls.load(Ordering::SeqCst)
    }

    pub fn dele_commits(&self) -> usize {
        self.counters.dele_commits.load(Ordering::SeqCst)
    }
}

impl Drop for Pop3ServerHandle {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn handle_pop3_client(
    stream: TcpStream,
    store: ShadowMailboxStore,
    counters: Arc<Pop3Counters>,
) -> std::io::Result<()> {
    let (read_half, mut writer) = stream.into_split();
    let mut reader = BufReader::new(read_half);

    writer
        .write_all(b"+OK mail-conformance POP3 ready\r\n")
        .await?;
    writer.flush().await?;

    let mut authed = false;
    let mut pending_user: Option<String> = None;
    let mut deleted_uids: BTreeSet<u32> = BTreeSet::new();
    let mut line = String::new();

    loop {
        line.clear();
        let n = reader.read_line(&mut line).await?;
        if n == 0 {
            break;
        }
        let trimmed = line.trim_end_matches(['\r', '\n']);
        let mut parts = trimmed.splitn(2, ' ');
        let cmd = parts.next().unwrap_or("").to_ascii_uppercase();
        let arg = parts.next().unwrap_or("").trim();

        match cmd.as_str() {
            "CAPA" => {
                writer
                    .write_all(b"+OK Capability list follows\r\nUSER\r\nUIDL\r\nTOP\r\n.\r\n")
                    .await?;
            }
            "USER" => {
                pending_user = Some(arg.to_string());
                writer.write_all(b"+OK user accepted\r\n").await?;
            }
            "PASS" => {
                let prof = store.profile();
                if prof.require_auth
                    && (pending_user.as_deref() != Some(prof.expected_username.as_str())
                        || arg != prof.expected_password)
                {
                    writer
                        .write_all(b"-ERR [AUTH] authentication failed\r\n")
                        .await?;
                } else {
                    authed = true;
                    writer.write_all(b"+OK mailbox locked\r\n").await?;
                }
            }
            "STAT" if authed => {
                let snap = store.folder_snapshot("INBOX");
                let (count, octets) = snap
                    .map(|f| {
                        let live: Vec<_> = f
                            .messages
                            .iter()
                            .filter(|m| !deleted_uids.contains(&m.uid))
                            .collect();
                        let bytes: usize = live.iter().map(|m| m.raw.len()).sum();
                        (live.len(), bytes)
                    })
                    .unwrap_or((0, 0));
                writer
                    .write_all(format!("+OK {count} {octets}\r\n").as_bytes())
                    .await?;
            }
            "LIST" if authed => {
                let snap = store.folder_snapshot("INBOX");
                if let Some(f) = snap {
                    writer.write_all(b"+OK scan listing follows\r\n").await?;
                    for (idx, m) in f.messages.iter().enumerate() {
                        if !deleted_uids.contains(&m.uid) {
                            writer
                                .write_all(format!("{} {}\r\n", idx + 1, m.raw.len()).as_bytes())
                                .await?;
                        }
                    }
                    writer.write_all(b".\r\n").await?;
                } else {
                    writer.write_all(b"-ERR no mailbox\r\n").await?;
                }
            }
            "UIDL" if authed => {
                counters.uidl_calls.fetch_add(1, Ordering::SeqCst);
                let snap = store.folder_snapshot("INBOX");
                if let Some(f) = snap {
                    writer.write_all(b"+OK unique-id listing\r\n").await?;
                    for (idx, m) in f.messages.iter().enumerate() {
                        if !deleted_uids.contains(&m.uid) {
                            writer
                                .write_all(
                                    format!("{} {}-{}\r\n", idx + 1, f.uid_validity, m.uid)
                                        .as_bytes(),
                                )
                                .await?;
                        }
                    }
                    writer.write_all(b".\r\n").await?;
                } else {
                    writer.write_all(b"-ERR no mailbox\r\n").await?;
                }
            }
            "RETR" if authed => {
                counters.retr_calls.fetch_add(1, Ordering::SeqCst);
                let idx = arg.parse::<usize>().unwrap_or(0);
                let msg = store
                    .folder_snapshot("INBOX")
                    .and_then(|f| idx.checked_sub(1).and_then(|i| f.messages.get(i).cloned()));
                if let Some(m) = msg.filter(|m| !deleted_uids.contains(&m.uid)) {
                    writer
                        .write_all(format!("+OK {} octets\r\n", m.raw.len()).as_bytes())
                        .await?;
                    write_dot_stuffed(&mut writer, &m.raw).await?;
                    writer.write_all(b".\r\n").await?;
                } else {
                    writer.write_all(b"-ERR no such message\r\n").await?;
                }
            }
            "TOP" if authed => {
                let mut sp = arg.split_whitespace();
                let idx = sp.next().and_then(|s| s.parse::<usize>().ok()).unwrap_or(0);
                let lines = sp.next().and_then(|s| s.parse::<usize>().ok()).unwrap_or(0);
                let msg = store
                    .folder_snapshot("INBOX")
                    .and_then(|f| idx.checked_sub(1).and_then(|i| f.messages.get(i).cloned()));
                if let Some(m) = msg.filter(|m| !deleted_uids.contains(&m.uid)) {
                    let text = String::from_utf8_lossy(&m.raw);
                    let (hdr, body) = text
                        .split_once("\r\n\r\n")
                        .or_else(|| text.split_once("\n\n"))
                        .unwrap_or((&text, ""));
                    let mut out = format!("{hdr}\r\n\r\n");
                    for ln in body.lines().take(lines) {
                        out.push_str(ln.trim_end_matches('\r'));
                        out.push_str("\r\n");
                    }
                    writer.write_all(b"+OK top of message\r\n").await?;
                    write_dot_stuffed(&mut writer, out.as_bytes()).await?;
                    writer.write_all(b".\r\n").await?;
                } else {
                    writer.write_all(b"-ERR no such message\r\n").await?;
                }
            }
            "DELE" if authed => {
                let idx = arg.parse::<usize>().unwrap_or(0);
                let msg = store
                    .folder_snapshot("INBOX")
                    .and_then(|f| idx.checked_sub(1).and_then(|i| f.messages.get(i).cloned()));
                if let Some(m) = msg {
                    deleted_uids.insert(m.uid);
                    writer.write_all(b"+OK message deleted\r\n").await?;
                } else {
                    writer.write_all(b"-ERR no such message\r\n").await?;
                }
            }
            "RSET" if authed => {
                deleted_uids.clear();
                writer.write_all(b"+OK reset\r\n").await?;
            }
            "NOOP" => {
                writer.write_all(b"+OK\r\n").await?;
            }
            "QUIT" => {
                if authed && !deleted_uids.is_empty() {
                    let uids: Vec<u32> = deleted_uids.iter().copied().collect();
                    let _ = store.update_flags(
                        "INBOX",
                        &uids,
                        crate::mailbox::FlagUpdateMode::Add,
                        &["\\Deleted".to_string()],
                    );
                    let _ = store.expunge("INBOX", Some(&uids));
                    counters
                        .dele_commits
                        .fetch_add(uids.len(), Ordering::SeqCst);
                }
                writer.write_all(b"+OK bye\r\n").await?;
                writer.flush().await?;
                break;
            }
            _ => {
                writer
                    .write_all(b"-ERR unknown or unauthorized command\r\n")
                    .await?;
            }
        }
        writer.flush().await?;
    }
    Ok(())
}

async fn write_dot_stuffed<W: AsyncWriteExt + Unpin>(
    writer: &mut W,
    raw: &[u8],
) -> std::io::Result<()> {
    let text = String::from_utf8_lossy(raw);
    for line in text.split('\n') {
        let clean = line.trim_end_matches('\r');
        if clean.starts_with('.') {
            writer.write_all(b".").await?;
        }
        writer.write_all(clean.as_bytes()).await?;
        writer.write_all(b"\r\n").await?;
    }
    Ok(())
}
