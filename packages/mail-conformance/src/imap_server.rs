//! Loopback RFC 3501 / 4315 / 6154 / 6851 IMAP4rev1 server backed by `ShadowMailboxStore`.

use crate::mailbox::{
    extract_header, FlagUpdateMode, MailboxFolder, ShadowMailboxStore, StoredMessage,
};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;

const CAPABILITY_LIST: &str =
    "IMAP4rev1 AUTH=PLAIN AUTH=ANONYMOUS UIDPLUS MOVE SPECIAL-USE NAMESPACE IDLE LITERAL+ CONDSTORE";

/// Handle to a running loopback IMAP4rev1 server.
pub struct ImapServerHandle {
    pub port: u16,
    pub store: ShadowMailboxStore,
    task: JoinHandle<()>,
}

impl ImapServerHandle {
    pub async fn start(store: ShadowMailboxStore) -> std::io::Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let port = listener.local_addr()?.port();
        let shared = store.clone();
        let task = tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let conn_store = shared.clone();
                tokio::spawn(async move {
                    let _ = handle_imap_client(stream, conn_store).await;
                });
            }
        });
        Ok(Self { port, store, task })
    }
}

impl Drop for ImapServerHandle {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn handle_imap_client(stream: TcpStream, store: ShadowMailboxStore) -> std::io::Result<()> {
    let (read_half, mut writer) = stream.into_split();
    let mut reader = BufReader::new(read_half);

    let greeting = format!("* OK [CAPABILITY {CAPABILITY_LIST}] mail-conformance IMAP ready\r\n");
    writer.write_all(greeting.as_bytes()).await?;
    writer.flush().await?;

    let mut selected_folder: Option<String> = None;
    let mut line = String::new();

    loop {
        line.clear();
        let n = reader.read_line(&mut line).await?;
        if n == 0 {
            break;
        }
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() {
            continue;
        }
        store.record_command(trimmed.to_string());

        let Some((tag, rest)) = split_first_token(trimmed) else {
            continue;
        };
        let Some((cmd_raw, args)) = split_first_token(rest) else {
            writer
                .write_all(format!("{tag} BAD missing command\r\n").as_bytes())
                .await?;
            writer.flush().await?;
            continue;
        };
        let cmd = cmd_raw.to_ascii_uppercase();

        match cmd.as_str() {
            "CAPABILITY" => {
                writer
                    .write_all(
                        format!(
                            "* CAPABILITY {CAPABILITY_LIST}\r\n{tag} OK CAPABILITY completed\r\n"
                        )
                        .as_bytes(),
                    )
                    .await?;
            }
            "NOOP" => {
                if let Some(ref folder_name) = selected_folder {
                    if let Some(folder) = store.folder_snapshot(folder_name) {
                        writer
                            .write_all(format!("* {} EXISTS\r\n", folder.messages.len()).as_bytes())
                            .await?;
                    }
                }
                writer
                    .write_all(format!("{tag} OK NOOP completed\r\n").as_bytes())
                    .await?;
            }
            "CHECK" => {
                writer
                    .write_all(format!("{tag} OK CHECK completed\r\n").as_bytes())
                    .await?;
            }
            "LOGOUT" => {
                writer
                    .write_all(
                        format!(
                            "* BYE mail-conformance logging out\r\n{tag} OK LOGOUT completed\r\n"
                        )
                        .as_bytes(),
                    )
                    .await?;
                writer.flush().await?;
                break;
            }
            "LOGIN" => {
                writer
                    .write_all(format!("{tag} OK LOGIN completed\r\n").as_bytes())
                    .await?;
            }
            "AUTHENTICATE" => {
                let parts: Vec<&str> = args.split_whitespace().collect();
                if parts.len() < 2 {
                    writer.write_all(b"+ \r\n").await?;
                    writer.flush().await?;
                    let mut auth_line = String::new();
                    let _ = reader.read_line(&mut auth_line).await?;
                }
                writer
                    .write_all(format!("{tag} OK AUTHENTICATE completed\r\n").as_bytes())
                    .await?;
            }
            "ENABLE" => {
                let mut enabled = Vec::new();
                for cap in args.split_whitespace() {
                    if cap.eq_ignore_ascii_case("CONDSTORE") {
                        enabled.push("CONDSTORE");
                    }
                }
                let line = if enabled.is_empty() {
                    format!("* ENABLED\r\n{tag} OK ENABLE completed\r\n")
                } else {
                    format!(
                        "* ENABLED {}\r\n{tag} OK ENABLE completed\r\n",
                        enabled.join(" ")
                    )
                };
                writer.write_all(line.as_bytes()).await?;
            }
            "NAMESPACE" => {
                writer
                    .write_all(
                        format!("* NAMESPACE ((\"\" \"/\")) NIL NIL\r\n{tag} OK NAMESPACE completed\r\n")
                            .as_bytes(),
                    )
                    .await?;
            }
            "LIST" | "LSUB" => {
                let tokens = parse_imap_tokens(args);
                let pattern = tokens.get(1).map(String::as_str).unwrap_or("*");
                let want_status = args.to_ascii_uppercase().contains("RETURN (STATUS");
                let folders = store.list_folders();
                for f in folders {
                    if !matches_imap_pattern(&f.name, pattern) {
                        continue;
                    }
                    let attrs = match f.special_use {
                        Some(su) => format!("\\HasNoChildren {}", su.imap_attr()),
                        None => "\\HasNoChildren".to_string(),
                    };
                    let resp_cmd = if cmd == "LSUB" { "LSUB" } else { "LIST" };
                    writer
                        .write_all(
                            format!("* {resp_cmd} ({attrs}) \"/\" {}\r\n", quote_imap(&f.name))
                                .as_bytes(),
                        )
                        .await?;
                    if want_status {
                        let unseen = count_unseen(&f);
                        writer
                            .write_all(
                                format!(
                                    "* STATUS {} (MESSAGES {} UNSEEN {} UIDNEXT {} UIDVALIDITY {})\r\n",
                                    quote_imap(&f.name),
                                    f.messages.len(),
                                    unseen,
                                    f.uid_next,
                                    f.uid_validity
                                )
                                .as_bytes(),
                            )
                            .await?;
                    }
                }
                writer
                    .write_all(format!("{tag} OK {cmd} completed\r\n").as_bytes())
                    .await?;
            }
            "STATUS" => {
                let tokens = parse_imap_tokens(args);
                let folder_name = tokens.first().map(String::as_str).unwrap_or("INBOX");
                if let Some(f) = store.folder_snapshot(folder_name) {
                    let upper_args = args.to_ascii_uppercase();
                    let mut items = Vec::new();
                    if upper_args.contains("MESSAGES") {
                        items.push(format!("MESSAGES {}", f.messages.len()));
                    }
                    if upper_args.contains("RECENT") {
                        items.push("RECENT 0".to_string());
                    }
                    if upper_args.contains("UIDNEXT") {
                        items.push(format!("UIDNEXT {}", f.uid_next));
                    }
                    if upper_args.contains("UIDVALIDITY") {
                        items.push(format!("UIDVALIDITY {}", f.uid_validity));
                    }
                    if upper_args.contains("UNSEEN") {
                        items.push(format!("UNSEEN {}", count_unseen(&f)));
                    }
                    if upper_args.contains("HIGHESTMODSEQ") {
                        items.push(format!("HIGHESTMODSEQ {}", f.highest_modseq));
                    }
                    writer
                        .write_all(
                            format!(
                                "* STATUS {} ({})\r\n{tag} OK STATUS completed\r\n",
                                quote_imap(&f.name),
                                items.join(" ")
                            )
                            .as_bytes(),
                        )
                        .await?;
                } else {
                    writer
                        .write_all(format!("{tag} NO mailbox not found\r\n").as_bytes())
                        .await?;
                }
            }
            "SELECT" | "EXAMINE" => {
                let tokens = parse_imap_tokens(args);
                let folder_name = tokens.first().map(String::as_str).unwrap_or("INBOX");
                if let Some(f) = store.folder_snapshot(folder_name) {
                    selected_folder = Some(f.name.clone());
                    let mode = if cmd == "EXAMINE" {
                        "READ-ONLY"
                    } else {
                        "READ-WRITE"
                    };
                    let resp = format!(
                        "* {} EXISTS\r\n\
                         * 0 RECENT\r\n\
                         * FLAGS (\\Answered \\Flagged \\Deleted \\Seen \\Draft)\r\n\
                         * OK [PERMANENTFLAGS (\\Answered \\Flagged \\Deleted \\Seen \\Draft \\*)] Flags permitted\r\n\
                         * OK [UIDVALIDITY {}] UIDs valid\r\n\
                         * OK [UIDNEXT {}] Predicted next UID\r\n\
                         * OK [HIGHESTMODSEQ {}] Highest\r\n\
                         {tag} OK [{mode}] {cmd} completed\r\n",
                        f.messages.len(),
                        f.uid_validity,
                        f.uid_next,
                        f.highest_modseq
                    );
                    writer.write_all(resp.as_bytes()).await?;
                } else {
                    writer
                        .write_all(format!("{tag} NO mailbox not found\r\n").as_bytes())
                        .await?;
                }
            }
            "CLOSE" => {
                if let Some(folder_name) = selected_folder.take() {
                    let _ = store.expunge(&folder_name, None);
                }
                writer
                    .write_all(format!("{tag} OK CLOSE completed\r\n").as_bytes())
                    .await?;
            }
            "CREATE" => {
                let tokens = parse_imap_tokens(args);
                let name = tokens.first().map(String::as_str).unwrap_or("");
                if !name.is_empty() && store.create_folder(name) {
                    writer
                        .write_all(format!("{tag} OK CREATE completed\r\n").as_bytes())
                        .await?;
                } else {
                    writer
                        .write_all(format!("{tag} NO CREATE failed\r\n").as_bytes())
                        .await?;
                }
            }
            "DELETE" => {
                let tokens = parse_imap_tokens(args);
                let name = tokens.first().map(String::as_str).unwrap_or("");
                if !name.is_empty() && store.delete_folder(name) {
                    writer
                        .write_all(format!("{tag} OK DELETE completed\r\n").as_bytes())
                        .await?;
                } else {
                    writer
                        .write_all(format!("{tag} NO DELETE failed\r\n").as_bytes())
                        .await?;
                }
            }
            "RENAME" => {
                let tokens = parse_imap_tokens(args);
                let old_name = tokens.first().map(String::as_str).unwrap_or("");
                let new_name = tokens.get(1).map(String::as_str).unwrap_or("");
                if !old_name.is_empty()
                    && !new_name.is_empty()
                    && store.rename_folder(old_name, new_name)
                {
                    writer
                        .write_all(format!("{tag} OK RENAME completed\r\n").as_bytes())
                        .await?;
                } else {
                    writer
                        .write_all(format!("{tag} NO RENAME failed\r\n").as_bytes())
                        .await?;
                }
            }
            "APPEND" => {
                handle_append(&mut reader, &mut writer, &store, tag, args).await?;
            }
            "EXPUNGE" => {
                if let Some(ref folder_name) = selected_folder {
                    let seqs = store.expunge(folder_name, None);
                    for seq in seqs {
                        writer
                            .write_all(format!("* {seq} EXPUNGE\r\n").as_bytes())
                            .await?;
                    }
                    writer
                        .write_all(format!("{tag} OK EXPUNGE completed\r\n").as_bytes())
                        .await?;
                } else {
                    writer
                        .write_all(format!("{tag} BAD no mailbox selected\r\n").as_bytes())
                        .await?;
                }
            }
            "IDLE" => {
                writer.write_all(b"+ idling\r\n").await?;
                writer.flush().await?;
                let mut idle_line = String::new();
                loop {
                    idle_line.clear();
                    let read = reader.read_line(&mut idle_line).await?;
                    if read == 0 || idle_line.trim().eq_ignore_ascii_case("DONE") {
                        break;
                    }
                }
                writer
                    .write_all(format!("{tag} OK IDLE terminated\r\n").as_bytes())
                    .await?;
            }
            "UID" => {
                let Some((sub_raw, sub_args)) = split_first_token(args) else {
                    writer
                        .write_all(format!("{tag} BAD missing UID subcommand\r\n").as_bytes())
                        .await?;
                    writer.flush().await?;
                    continue;
                };
                let sub = sub_raw.to_ascii_uppercase();
                let Some(ref folder_name) = selected_folder else {
                    writer
                        .write_all(format!("{tag} BAD no mailbox selected\r\n").as_bytes())
                        .await?;
                    writer.flush().await?;
                    continue;
                };
                match sub.as_str() {
                    "SEARCH" => {
                        handle_search(&mut writer, &store, folder_name, tag, sub_args, true)
                            .await?;
                    }
                    "FETCH" => {
                        if store.faults().should_disconnect_on_fetch() {
                            return Ok(());
                        }
                        handle_fetch(&mut writer, &store, folder_name, tag, sub_args, true).await?;
                    }
                    "STORE" => {
                        handle_store(&mut writer, &store, folder_name, tag, sub_args, true).await?;
                    }
                    "COPY" => {
                        handle_copy(&mut writer, &store, folder_name, tag, sub_args, true).await?;
                    }
                    "MOVE" => {
                        handle_move(&mut writer, &store, folder_name, tag, sub_args, true).await?;
                    }
                    "EXPUNGE" => {
                        let uids = resolve_uid_set(&store, folder_name, sub_args.trim(), true);
                        let seqs = store.expunge(folder_name, Some(&uids));
                        for seq in seqs {
                            writer
                                .write_all(format!("* {seq} EXPUNGE\r\n").as_bytes())
                                .await?;
                        }
                        writer
                            .write_all(format!("{tag} OK UID EXPUNGE completed\r\n").as_bytes())
                            .await?;
                    }
                    _ => {
                        writer
                            .write_all(format!("{tag} BAD unsupported UID {sub}\r\n").as_bytes())
                            .await?;
                    }
                }
            }
            "SEARCH" => {
                if let Some(ref folder_name) = selected_folder {
                    handle_search(&mut writer, &store, folder_name, tag, args, false).await?;
                } else {
                    writer
                        .write_all(format!("{tag} BAD no mailbox selected\r\n").as_bytes())
                        .await?;
                }
            }
            "FETCH" => {
                if let Some(ref folder_name) = selected_folder {
                    if store.faults().should_disconnect_on_fetch() {
                        return Ok(());
                    }
                    handle_fetch(&mut writer, &store, folder_name, tag, args, false).await?;
                } else {
                    writer
                        .write_all(format!("{tag} BAD no mailbox selected\r\n").as_bytes())
                        .await?;
                }
            }
            "STORE" => {
                if let Some(ref folder_name) = selected_folder {
                    handle_store(&mut writer, &store, folder_name, tag, args, false).await?;
                } else {
                    writer
                        .write_all(format!("{tag} BAD no mailbox selected\r\n").as_bytes())
                        .await?;
                }
            }
            "COPY" => {
                if let Some(ref folder_name) = selected_folder {
                    handle_copy(&mut writer, &store, folder_name, tag, args, false).await?;
                } else {
                    writer
                        .write_all(format!("{tag} BAD no mailbox selected\r\n").as_bytes())
                        .await?;
                }
            }
            "MOVE" => {
                if let Some(ref folder_name) = selected_folder {
                    handle_move(&mut writer, &store, folder_name, tag, args, false).await?;
                } else {
                    writer
                        .write_all(format!("{tag} BAD no mailbox selected\r\n").as_bytes())
                        .await?;
                }
            }
            _ => {
                writer
                    .write_all(format!("{tag} BAD unsupported command {cmd}\r\n").as_bytes())
                    .await?;
            }
        }
        writer.flush().await?;
    }

    Ok(())
}

async fn handle_append<R: AsyncBufReadExt + Unpin, W: AsyncWriteExt + Unpin>(
    reader: &mut R,
    writer: &mut W,
    store: &ShadowMailboxStore,
    tag: &str,
    args: &str,
) -> std::io::Result<()> {
    let Some(open_brace) = args.rfind('{') else {
        writer
            .write_all(format!("{tag} BAD APPEND requires literal\r\n").as_bytes())
            .await?;
        return Ok(());
    };
    let Some(close_brace) = args[open_brace..].find('}') else {
        writer
            .write_all(format!("{tag} BAD malformed APPEND literal\r\n").as_bytes())
            .await?;
        return Ok(());
    };
    let literal_spec = &args[open_brace + 1..open_brace + close_brace];
    let non_sync = literal_spec.ends_with('+');
    let len_str = literal_spec.trim_end_matches('+');
    let Ok(literal_len) = len_str.parse::<usize>() else {
        writer
            .write_all(format!("{tag} BAD invalid APPEND literal size\r\n").as_bytes())
            .await?;
        return Ok(());
    };

    let prefix = args[..open_brace].trim();
    let tokens = parse_imap_tokens(prefix);
    let folder = tokens.first().map(String::as_str).unwrap_or("Drafts");
    let flags = extract_paren_flags(prefix);

    if !non_sync {
        writer.write_all(b"+ Ready for literal data\r\n").await?;
        writer.flush().await?;
    }
    let mut raw = vec![0u8; literal_len];
    reader.read_exact(&mut raw).await?;
    let mut tail = String::new();
    let _ = reader.read_line(&mut tail).await?;

    let flag_refs: Vec<&str> = flags.iter().map(String::as_str).collect();
    if let Some(uid) = store.deliver(folder, raw, &flag_refs, "15-Dec-2026 12:00:00 +0000") {
        let validity = store
            .folder_snapshot(folder)
            .map(|f| f.uid_validity)
            .unwrap_or(1000);
        writer
            .write_all(
                format!("{tag} OK [APPENDUID {validity} {uid}] APPEND completed\r\n").as_bytes(),
            )
            .await?;
    } else {
        writer
            .write_all(format!("{tag} NO [TRYCREATE] mailbox not found\r\n").as_bytes())
            .await?;
    }
    Ok(())
}

async fn handle_search<W: AsyncWriteExt + Unpin>(
    writer: &mut W,
    store: &ShadowMailboxStore,
    folder_name: &str,
    tag: &str,
    args: &str,
    by_uid: bool,
) -> std::io::Result<()> {
    let Some(folder) = store.folder_snapshot(folder_name) else {
        writer
            .write_all(format!("{tag} NO mailbox not found\r\n").as_bytes())
            .await?;
        return Ok(());
    };
    let tokens = parse_imap_tokens(args);
    let mut matches = Vec::new();
    for (idx, msg) in folder.messages.iter().enumerate() {
        let seq = (idx + 1) as u32;
        if matches_search_criteria(msg, seq, &tokens, &folder) {
            matches.push(if by_uid { msg.uid } else { seq });
        }
    }
    let line = if matches.is_empty() {
        "* SEARCH\r\n".to_string()
    } else {
        let joined: Vec<String> = matches.iter().map(ToString::to_string).collect();
        format!("* SEARCH {}\r\n", joined.join(" "))
    };
    writer.write_all(line.as_bytes()).await?;
    writer
        .write_all(format!("{tag} OK SEARCH completed\r\n").as_bytes())
        .await?;
    Ok(())
}

async fn handle_fetch<W: AsyncWriteExt + Unpin>(
    writer: &mut W,
    store: &ShadowMailboxStore,
    folder_name: &str,
    tag: &str,
    args: &str,
    by_uid: bool,
) -> std::io::Result<()> {
    let Some((set_str, items_raw)) = split_first_token(args) else {
        writer
            .write_all(format!("{tag} BAD missing FETCH arguments\r\n").as_bytes())
            .await?;
        return Ok(());
    };
    let Some(folder) = store.folder_snapshot(folder_name) else {
        writer
            .write_all(format!("{tag} NO mailbox not found\r\n").as_bytes())
            .await?;
        return Ok(());
    };
    let (items_part, changed_since) = split_changedsince(items_raw);
    let items = expand_fetch_items(items_part);
    let target_uids = resolve_uid_set(store, folder_name, set_str, by_uid);
    let mut mark_seen_uids = Vec::new();

    for (idx, msg) in folder.messages.iter().enumerate() {
        if !target_uids.contains(&msg.uid) {
            continue;
        }
        if let Some(since) = changed_since {
            if msg.modseq <= since {
                continue;
            }
        }
        let seq = idx + 1;
        let mut resp = Vec::new();
        resp.extend_from_slice(format!("* {seq} FETCH (").as_bytes());
        let mut first = true;
        let mut wrote_uid = false;
        let mut wrote_modseq = false;

        for item in &items {
            let upper = item.to_ascii_uppercase();
            if upper == "UID" {
                wrote_uid = true;
                push_sep(&mut resp, &mut first);
                resp.extend_from_slice(format!("UID {}", msg.uid).as_bytes());
            } else if upper == "MODSEQ" {
                wrote_modseq = true;
                push_sep(&mut resp, &mut first);
                resp.extend_from_slice(format!("MODSEQ ({})", msg.modseq).as_bytes());
            } else if upper == "FLAGS" {
                push_sep(&mut resp, &mut first);
                let flags: Vec<&str> = msg.flags.iter().map(String::as_str).collect();
                resp.extend_from_slice(format!("FLAGS ({})", flags.join(" ")).as_bytes());
            } else if upper == "INTERNALDATE" {
                push_sep(&mut resp, &mut first);
                resp.extend_from_slice(
                    format!("INTERNALDATE {}", quote_imap(&msg.internal_date)).as_bytes(),
                );
            } else if upper == "RFC822.SIZE" {
                push_sep(&mut resp, &mut first);
                resp.extend_from_slice(format!("RFC822.SIZE {}", msg.raw.len()).as_bytes());
            } else if upper == "ENVELOPE" {
                push_sep(&mut resp, &mut first);
                resp.extend_from_slice(format!("ENVELOPE {}", format_envelope(msg)).as_bytes());
            } else if upper == "BODYSTRUCTURE" || upper == "BODY" {
                push_sep(&mut resp, &mut first);
                let lines = msg.raw.iter().filter(|&&b| b == b'\n').count();
                resp.extend_from_slice(
                    format!(
                        "{upper} (\"TEXT\" \"PLAIN\" (\"CHARSET\" \"UTF-8\") NIL NIL \"7BIT\" {} {})",
                        msg.raw.len(),
                        lines
                    )
                    .as_bytes(),
                );
            } else if upper == "RFC822" || upper == "BODY[]" || upper == "BODY.PEEK[]" {
                if !upper.contains("PEEK") {
                    mark_seen_uids.push(msg.uid);
                }
                let label = if upper == "RFC822" {
                    "RFC822"
                } else {
                    "BODY[]"
                };
                push_sep(&mut resp, &mut first);
                resp.extend_from_slice(format!("{label} {{{}}}\r\n", msg.raw.len()).as_bytes());
                resp.extend_from_slice(&msg.raw);
            } else if upper == "RFC822.HEADER"
                || upper == "BODY[HEADER]"
                || upper == "BODY.PEEK[HEADER]"
            {
                let header_bytes = extract_raw_headers(&msg.raw);
                let label = if upper == "RFC822.HEADER" {
                    "RFC822.HEADER"
                } else {
                    "BODY[HEADER]"
                };
                push_sep(&mut resp, &mut first);
                resp.extend_from_slice(
                    format!("{label} {{{}}}\r\n", header_bytes.len()).as_bytes(),
                );
                resp.extend_from_slice(&header_bytes);
            } else if upper == "BODY[TEXT]" || upper == "BODY.PEEK[TEXT]" {
                if !upper.contains("PEEK") {
                    mark_seen_uids.push(msg.uid);
                }
                let body_bytes = extract_raw_body(&msg.raw);
                push_sep(&mut resp, &mut first);
                resp.extend_from_slice(
                    format!("BODY[TEXT] {{{}}}\r\n", body_bytes.len()).as_bytes(),
                );
                resp.extend_from_slice(&body_bytes);
            } else if upper.starts_with("BODY.PEEK[HEADER.FIELDS")
                || upper.starts_with("BODY[HEADER.FIELDS")
            {
                let fields_spec = extract_header_fields_list(item);
                let filtered = filter_raw_headers(&msg.raw, &fields_spec);
                let bracket_part = item.find('[').map(|i| &item[i..]).unwrap_or("[HEADER]");
                push_sep(&mut resp, &mut first);
                resp.extend_from_slice(
                    format!("BODY{bracket_part} {{{}}}\r\n", filtered.len()).as_bytes(),
                );
                resp.extend_from_slice(&filtered);
            }
        }

        if by_uid && !wrote_uid {
            push_sep(&mut resp, &mut first);
            resp.extend_from_slice(format!("UID {}", msg.uid).as_bytes());
        }
        if changed_since.is_some() && !wrote_modseq {
            push_sep(&mut resp, &mut first);
            resp.extend_from_slice(format!("MODSEQ ({})", msg.modseq).as_bytes());
        }
        resp.extend_from_slice(b")\r\n");
        writer.write_all(&resp).await?;
    }

    if !mark_seen_uids.is_empty() {
        store.update_flags(
            folder_name,
            &mark_seen_uids,
            FlagUpdateMode::Add,
            &["\\Seen".to_string()],
        );
    }

    writer
        .write_all(format!("{tag} OK FETCH completed\r\n").as_bytes())
        .await?;
    Ok(())
}

async fn handle_store<W: AsyncWriteExt + Unpin>(
    writer: &mut W,
    store: &ShadowMailboxStore,
    folder_name: &str,
    tag: &str,
    args: &str,
    by_uid: bool,
) -> std::io::Result<()> {
    let Some((set_str, rest)) = split_first_token(args) else {
        writer
            .write_all(format!("{tag} BAD missing STORE args\r\n").as_bytes())
            .await?;
        return Ok(());
    };
    let Some((op_raw, flags_raw)) = split_first_token(rest) else {
        writer
            .write_all(format!("{tag} BAD missing STORE op\r\n").as_bytes())
            .await?;
        return Ok(());
    };
    let op_upper = op_raw.to_ascii_uppercase();
    let silent = op_upper.contains(".SILENT");
    let mode = if op_upper.starts_with('+') {
        FlagUpdateMode::Add
    } else if op_upper.starts_with('-') {
        FlagUpdateMode::Remove
    } else {
        FlagUpdateMode::Replace
    };
    let flags = extract_paren_flags(flags_raw);
    let target_uids = resolve_uid_set(store, folder_name, set_str, by_uid);
    let updated = store.update_flags(folder_name, &target_uids, mode, &flags);
    if !silent {
        for (seq, uid, new_flags) in updated {
            writer
                .write_all(
                    format!(
                        "* {seq} FETCH (UID {uid} FLAGS ({}))\r\n",
                        new_flags.join(" ")
                    )
                    .as_bytes(),
                )
                .await?;
        }
    }
    writer
        .write_all(format!("{tag} OK STORE completed\r\n").as_bytes())
        .await?;
    Ok(())
}

async fn handle_copy<W: AsyncWriteExt + Unpin>(
    writer: &mut W,
    store: &ShadowMailboxStore,
    folder_name: &str,
    tag: &str,
    args: &str,
    by_uid: bool,
) -> std::io::Result<()> {
    let Some((set_str, dst_raw)) = split_first_token(args) else {
        writer
            .write_all(format!("{tag} BAD missing COPY args\r\n").as_bytes())
            .await?;
        return Ok(());
    };
    let tokens = parse_imap_tokens(dst_raw);
    let dst = tokens.first().map(String::as_str).unwrap_or("");
    let uids = resolve_uid_set(store, folder_name, set_str, by_uid);
    if let Some((dst_validity, src_uids, dst_uids)) = store.copy_messages(folder_name, &uids, dst) {
        if !src_uids.is_empty() {
            let src_csv: Vec<String> = src_uids.iter().map(ToString::to_string).collect();
            let dst_csv: Vec<String> = dst_uids.iter().map(ToString::to_string).collect();
            writer
                .write_all(
                    format!(
                        "{tag} OK [COPYUID {dst_validity} {} {}] COPY completed\r\n",
                        src_csv.join(","),
                        dst_csv.join(",")
                    )
                    .as_bytes(),
                )
                .await?;
        } else {
            writer
                .write_all(format!("{tag} OK COPY completed\r\n").as_bytes())
                .await?;
        }
    } else {
        writer
            .write_all(format!("{tag} NO [TRYCREATE] destination not found\r\n").as_bytes())
            .await?;
    }
    Ok(())
}

async fn handle_move<W: AsyncWriteExt + Unpin>(
    writer: &mut W,
    store: &ShadowMailboxStore,
    folder_name: &str,
    tag: &str,
    args: &str,
    by_uid: bool,
) -> std::io::Result<()> {
    let Some((set_str, dst_raw)) = split_first_token(args) else {
        writer
            .write_all(format!("{tag} BAD missing MOVE args\r\n").as_bytes())
            .await?;
        return Ok(());
    };
    let tokens = parse_imap_tokens(dst_raw);
    let dst = tokens.first().map(String::as_str).unwrap_or("");
    let uids = resolve_uid_set(store, folder_name, set_str, by_uid);
    if let Some(moved) = store.move_messages(folder_name, &uids, dst) {
        if !moved.src_uids.is_empty() {
            let src_csv: Vec<String> = moved.src_uids.iter().map(ToString::to_string).collect();
            let dst_csv: Vec<String> = moved.dst_uids.iter().map(ToString::to_string).collect();
            writer
                .write_all(
                    format!(
                        "* OK [COPYUID {} {} {}]\r\n",
                        moved.dst_validity,
                        src_csv.join(","),
                        dst_csv.join(",")
                    )
                    .as_bytes(),
                )
                .await?;
        }
        for seq in moved.expunged_seqs {
            writer
                .write_all(format!("* {seq} EXPUNGE\r\n").as_bytes())
                .await?;
        }
        writer
            .write_all(format!("{tag} OK MOVE completed\r\n").as_bytes())
            .await?;
    } else {
        writer
            .write_all(format!("{tag} NO [TRYCREATE] destination not found\r\n").as_bytes())
            .await?;
    }
    Ok(())
}

fn push_sep(buf: &mut Vec<u8>, first: &mut bool) {
    if !*first {
        buf.push(b' ');
    }
    *first = false;
}

fn count_unseen(folder: &MailboxFolder) -> usize {
    folder
        .messages
        .iter()
        .filter(|m| !m.flags.iter().any(|f| f.eq_ignore_ascii_case("\\Seen")))
        .count()
}

fn resolve_uid_set(
    store: &ShadowMailboxStore,
    folder_name: &str,
    set_str: &str,
    by_uid: bool,
) -> Vec<u32> {
    let Some(folder) = store.folder_snapshot(folder_name) else {
        return Vec::new();
    };
    if folder.messages.is_empty() {
        return Vec::new();
    }
    let max_val = if by_uid {
        folder.messages.iter().map(|m| m.uid).max().unwrap_or(0)
    } else {
        folder.messages.len() as u32
    };
    let ranges = parse_sequence_ranges(set_str, max_val);
    folder
        .messages
        .iter()
        .enumerate()
        .filter_map(|(idx, msg)| {
            let val = if by_uid { msg.uid } else { (idx + 1) as u32 };
            if ranges.iter().any(|&(lo, hi)| val >= lo && val <= hi) {
                Some(msg.uid)
            } else {
                None
            }
        })
        .collect()
}

fn parse_sequence_ranges(set_str: &str, max_val: u32) -> Vec<(u32, u32)> {
    let mut ranges = Vec::new();
    for part in set_str.split(',') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        if let Some((a, b)) = part.split_once(':') {
            let lo = parse_seq_num(a, max_val);
            let hi = parse_seq_num(b, max_val);
            if lo <= hi {
                ranges.push((lo, hi));
            } else {
                ranges.push((hi, lo));
            }
        } else {
            let n = parse_seq_num(part, max_val);
            ranges.push((n, n));
        }
    }
    ranges
}

fn parse_seq_num(raw: &str, max_val: u32) -> u32 {
    if raw.trim() == "*" {
        max_val
    } else {
        raw.trim().parse::<u32>().unwrap_or(0)
    }
}

fn split_changedsince(items_raw: &str) -> (&str, Option<u64>) {
    let upper = items_raw.to_ascii_uppercase();
    let Some(pos) = upper.find("(CHANGEDSINCE") else {
        return (items_raw, None);
    };
    let rest = &items_raw[pos + "(CHANGEDSINCE".len()..];
    let modseq = rest
        .trim_start()
        .split(|c: char| !c.is_ascii_digit())
        .next()
        .and_then(|digits| digits.parse::<u64>().ok());
    (items_raw[..pos].trim_end(), modseq)
}

fn expand_fetch_items(items_raw: &str) -> Vec<String> {
    let trimmed = items_raw.trim();
    let inner = if trimmed.starts_with('(') && trimmed.ends_with(')') {
        &trimmed[1..trimmed.len() - 1]
    } else {
        trimmed
    };
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut bracket_depth = 0usize;
    let mut paren_depth = 0usize;

    for ch in inner.chars() {
        match ch {
            '[' => {
                bracket_depth += 1;
                cur.push(ch);
            }
            ']' => {
                bracket_depth = bracket_depth.saturating_sub(1);
                cur.push(ch);
            }
            '(' => {
                paren_depth += 1;
                cur.push(ch);
            }
            ')' => {
                paren_depth = paren_depth.saturating_sub(1);
                cur.push(ch);
            }
            ' ' | '\t' if bracket_depth == 0 && paren_depth == 0 => {
                if !cur.is_empty() {
                    push_expanded_macro(&mut out, &cur);
                    cur.clear();
                }
            }
            _ => cur.push(ch),
        }
    }
    if !cur.is_empty() {
        push_expanded_macro(&mut out, &cur);
    }
    out
}

fn push_expanded_macro(out: &mut Vec<String>, token: &str) {
    match token.to_ascii_uppercase().as_str() {
        "FAST" => {
            out.push("FLAGS".to_string());
            out.push("INTERNALDATE".to_string());
            out.push("RFC822.SIZE".to_string());
        }
        "ALL" => {
            out.push("FLAGS".to_string());
            out.push("INTERNALDATE".to_string());
            out.push("RFC822.SIZE".to_string());
            out.push("ENVELOPE".to_string());
        }
        "FULL" => {
            out.push("FLAGS".to_string());
            out.push("INTERNALDATE".to_string());
            out.push("RFC822.SIZE".to_string());
            out.push("ENVELOPE".to_string());
            out.push("BODY".to_string());
        }
        _ => out.push(token.to_string()),
    }
}

fn matches_search_criteria(
    msg: &StoredMessage,
    seq: u32,
    tokens: &[String],
    folder: &MailboxFolder,
) -> bool {
    let max_uid = folder.messages.iter().map(|m| m.uid).max().unwrap_or(0);
    let mut i = 0;
    while i < tokens.len() {
        let t = tokens[i].to_ascii_uppercase();
        match t.as_str() {
            "CHARSET" => {
                i += 2;
            }
            "ALL" => {
                i += 1;
            }
            "UNSEEN" => {
                if msg.flags.iter().any(|f| f.eq_ignore_ascii_case("\\Seen")) {
                    return false;
                }
                i += 1;
            }
            "SEEN" => {
                if !msg.flags.iter().any(|f| f.eq_ignore_ascii_case("\\Seen")) {
                    return false;
                }
                i += 1;
            }
            "FLAGGED" => {
                if !msg
                    .flags
                    .iter()
                    .any(|f| f.eq_ignore_ascii_case("\\Flagged"))
                {
                    return false;
                }
                i += 1;
            }
            "UNFLAGGED" => {
                if msg
                    .flags
                    .iter()
                    .any(|f| f.eq_ignore_ascii_case("\\Flagged"))
                {
                    return false;
                }
                i += 1;
            }
            "DELETED" => {
                if !msg
                    .flags
                    .iter()
                    .any(|f| f.eq_ignore_ascii_case("\\Deleted"))
                {
                    return false;
                }
                i += 1;
            }
            "UNDELETED" => {
                if msg
                    .flags
                    .iter()
                    .any(|f| f.eq_ignore_ascii_case("\\Deleted"))
                {
                    return false;
                }
                i += 1;
            }
            "NOT" => {
                let next_tok = tokens.get(i + 1).map(|s| s.to_ascii_uppercase());
                match next_tok.as_deref() {
                    Some("SEEN") => {
                        if msg.flags.iter().any(|f| f.eq_ignore_ascii_case("\\Seen")) {
                            return false;
                        }
                        i += 2;
                    }
                    Some("DELETED") => {
                        if msg
                            .flags
                            .iter()
                            .any(|f| f.eq_ignore_ascii_case("\\Deleted"))
                        {
                            return false;
                        }
                        i += 2;
                    }
                    Some("FLAGGED") => {
                        if msg
                            .flags
                            .iter()
                            .any(|f| f.eq_ignore_ascii_case("\\Flagged"))
                        {
                            return false;
                        }
                        i += 2;
                    }
                    _ => i += 1,
                }
            }
            "UID" => {
                if let Some(range_str) = tokens.get(i + 1) {
                    let ranges = parse_sequence_ranges(range_str, max_uid);
                    if !ranges
                        .iter()
                        .any(|&(lo, hi)| msg.uid >= lo && msg.uid <= hi)
                    {
                        return false;
                    }
                }
                i += 2;
            }
            "HEADER" => {
                if let (Some(field), Some(val)) = (tokens.get(i + 1), tokens.get(i + 2)) {
                    let got = extract_header(&msg.raw, field).unwrap_or_default();
                    if !got.to_ascii_lowercase().contains(&val.to_ascii_lowercase()) {
                        return false;
                    }
                }
                i += 3;
            }
            "FROM" => {
                if let Some(val) = tokens.get(i + 1) {
                    let got = extract_header(&msg.raw, "from").unwrap_or_default();
                    if !got.to_ascii_lowercase().contains(&val.to_ascii_lowercase()) {
                        return false;
                    }
                }
                i += 2;
            }
            "SUBJECT" => {
                if let Some(val) = tokens.get(i + 1) {
                    let got = extract_header(&msg.raw, "subject").unwrap_or_default();
                    if !got.to_ascii_lowercase().contains(&val.to_ascii_lowercase()) {
                        return false;
                    }
                }
                i += 2;
            }
            "TEXT" | "BODY" => {
                if let Some(val) = tokens.get(i + 1) {
                    let needle = val.to_ascii_lowercase();
                    let raw_hay = String::from_utf8_lossy(&msg.raw).to_ascii_lowercase();
                    let decoded_hay = decoded_searchable_body(&msg.raw).to_ascii_lowercase();
                    if !raw_hay.contains(&needle) && !decoded_hay.contains(&needle) {
                        return false;
                    }
                }
                i += 2;
            }
            "SINCE" | "BEFORE" | "SENTBEFORE" | "SENTSINCE" => {
                i += 2;
            }
            other
                if other
                    .chars()
                    .all(|c| c.is_ascii_digit() || c == ':' || c == '*' || c == ',') =>
            {
                let ranges = parse_sequence_ranges(other, folder.messages.len() as u32);
                if !ranges.iter().any(|&(lo, hi)| seq >= lo && seq <= hi) {
                    return false;
                }
                i += 1;
            }
            _ => {
                i += 1;
            }
        }
    }
    true
}

fn format_envelope(msg: &StoredMessage) -> String {
    let date = opt_imap_str(extract_header(&msg.raw, "date").as_deref());
    let subject = opt_imap_str(extract_header(&msg.raw, "subject").as_deref());
    let from = format_addr_list(extract_header(&msg.raw, "from").as_deref());
    let to = format_addr_list(extract_header(&msg.raw, "to").as_deref());
    let cc = format_addr_list(extract_header(&msg.raw, "cc").as_deref());
    let in_reply_to = opt_imap_str(extract_header(&msg.raw, "in-reply-to").as_deref());
    let message_id = opt_imap_str(extract_header(&msg.raw, "message-id").as_deref());
    format!("({date} {subject} {from} {from} {from} {to} {cc} NIL {in_reply_to} {message_id})")
}

fn opt_imap_str(val: Option<&str>) -> String {
    match val {
        Some(v) => quote_imap(v),
        None => "NIL".to_string(),
    }
}

fn format_addr_list(header: Option<&str>) -> String {
    let Some(raw) = header else {
        return "NIL".to_string();
    };
    let mut parts = Vec::new();
    for entry in raw.split(',') {
        let entry = entry.trim();
        if entry.is_empty() {
            continue;
        }
        let (name, addr) = if let (Some(lt), Some(gt)) = (entry.find('<'), entry.find('>')) {
            let n = entry[..lt].trim().trim_matches('"');
            let a = entry[lt + 1..gt].trim();
            (if n.is_empty() { None } else { Some(n) }, a)
        } else {
            (None, entry)
        };
        if let Some((local, host)) = addr.split_once('@') {
            parts.push(format!(
                "({} NIL {} {})",
                opt_imap_str(name),
                quote_imap(local),
                quote_imap(host)
            ));
        }
    }
    if parts.is_empty() {
        "NIL".to_string()
    } else {
        format!("({})", parts.join(" "))
    }
}

fn extract_raw_headers(raw: &[u8]) -> Vec<u8> {
    if let Some(pos) = find_bytes(raw, b"\r\n\r\n") {
        let mut out = raw[..pos].to_vec();
        out.extend_from_slice(b"\r\n\r\n");
        return out;
    }
    if let Some(pos) = find_bytes(raw, b"\n\n") {
        let mut out = raw[..pos].to_vec();
        out.extend_from_slice(b"\r\n\r\n");
        return out;
    }
    raw.to_vec()
}

fn extract_raw_body(raw: &[u8]) -> Vec<u8> {
    if let Some(pos) = find_bytes(raw, b"\r\n\r\n") {
        return raw[pos + 4..].to_vec();
    }
    if let Some(pos) = find_bytes(raw, b"\n\n") {
        return raw[pos + 2..].to_vec();
    }
    Vec::new()
}

fn extract_header_fields_list(item: &str) -> Vec<String> {
    if let (Some(open), Some(close)) = (item.find('('), item.rfind(')')) {
        if close > open {
            return item[open + 1..close]
                .split_whitespace()
                .map(|s| s.trim_matches('"').to_ascii_lowercase())
                .collect();
        }
    }
    Vec::new()
}

fn filter_raw_headers(raw: &[u8], wanted: &[String]) -> Vec<u8> {
    let header_bytes = extract_raw_headers(raw);
    let text = String::from_utf8_lossy(&header_bytes);
    let mut out = String::new();
    let mut keep_current = false;
    for line in text.lines() {
        let line = line.trim_end_matches('\r');
        if line.is_empty() {
            break;
        }
        if line.starts_with(' ') || line.starts_with('\t') {
            if keep_current {
                out.push_str(line);
                out.push_str("\r\n");
            }
            continue;
        }
        keep_current = line
            .split_once(':')
            .is_some_and(|(name, _)| wanted.iter().any(|w| w.eq_ignore_ascii_case(name.trim())));
        if keep_current {
            out.push_str(line);
            out.push_str("\r\n");
        }
    }
    out.push_str("\r\n");
    out.into_bytes()
}

fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn matches_imap_pattern(folder: &str, pattern: &str) -> bool {
    if pattern == "*" || pattern == "%" || pattern.is_empty() {
        return true;
    }
    folder.eq_ignore_ascii_case(pattern)
}

fn split_first_token(input: &str) -> Option<(&str, &str)> {
    let s = input.trim_start();
    if s.is_empty() {
        return None;
    }
    if let Some(pos) = s.find(|c: char| c.is_ascii_whitespace()) {
        Some((&s[..pos], s[pos..].trim_start()))
    } else {
        Some((s, ""))
    }
}

fn parse_imap_tokens(input: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut chars = input.chars().peekable();
    while let Some(&c) = chars.peek() {
        if c.is_ascii_whitespace() {
            chars.next();
            continue;
        }
        if c == '"' {
            chars.next();
            let mut val = String::new();
            while let Some(ch) = chars.next() {
                if ch == '\\' {
                    if let Some(escaped) = chars.next() {
                        val.push(escaped);
                    }
                } else if ch == '"' {
                    break;
                } else {
                    val.push(ch);
                }
            }
            out.push(val);
        } else if c == '(' {
            chars.next();
            let mut depth = 1usize;
            for ch in chars.by_ref() {
                if ch == '(' {
                    depth += 1;
                } else if ch == ')' {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
            }
        } else {
            let mut val = String::new();
            while let Some(&ch) = chars.peek() {
                if ch.is_ascii_whitespace() {
                    break;
                }
                val.push(ch);
                chars.next();
            }
            out.push(val);
        }
    }
    out
}

fn extract_paren_flags(input: &str) -> Vec<String> {
    let trimmed = input.trim();
    let inner = if let (Some(open), Some(close)) = (trimmed.find('('), trimmed.rfind(')')) {
        if close > open {
            &trimmed[open + 1..close]
        } else {
            trimmed
        }
    } else {
        trimmed
    };
    inner.split_whitespace().map(ToString::to_string).collect()
}

fn quote_imap(s: &str) -> String {
    let escaped = s.replace('\\', "\\\\").replace('"', "\\\"");
    format!("\"{escaped}\"")
}

fn decoded_searchable_body(raw: &[u8]) -> String {
    let body = extract_raw_body(raw);
    let cte = extract_header(raw, "content-transfer-encoding")
        .unwrap_or_default()
        .to_ascii_lowercase();
    if cte.contains("base64") {
        let decoded = decode_base64_loose(&body);
        return String::from_utf8_lossy(&decoded).into_owned();
    }
    String::from_utf8_lossy(&body).into_owned()
}

fn decode_base64_loose(input: &[u8]) -> Vec<u8> {
    let mut vals = Vec::with_capacity(input.len());
    for &b in input {
        let v = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            _ => continue,
        };
        vals.push(v);
    }
    let mut out = Vec::with_capacity((vals.len() * 3) / 4);
    let mut i = 0;
    while i + 1 < vals.len() {
        let a = vals[i];
        let b = vals[i + 1];
        out.push((a << 2) | (b >> 4));
        if i + 2 < vals.len() {
            let c = vals[i + 2];
            out.push((b << 4) | (c >> 2));
            if i + 3 < vals.len() {
                let d = vals[i + 3];
                out.push((c << 6) | d);
            }
        }
        i += 4;
    }
    out
}
