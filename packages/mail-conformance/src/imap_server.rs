//! Hardened loopback RFC 3501 / 9051 / 7162 / 6855 / 2177 / 3207 IMAP server
//! backed by `ShadowMailboxStore`.

use crate::mailbox::{
    decode_mutf7, encode_mutf7, extract_all_headers, extract_header, FlagUpdateMode, ImapProfile,
    MailboxFolder, ShadowMailboxStore, StoredMessage,
};
use crate::tls::LoopbackTls;
use base64::Engine;
use chrono::{DateTime, NaiveDate};
use std::collections::BTreeSet;
use tokio::io::{
    AsyncBufRead, AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader,
};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;

/// Handle to a running loopback IMAP server.
pub struct ImapServerHandle {
    pub port: u16,
    pub store: ShadowMailboxStore,
    pub tls: Option<LoopbackTls>,
    task: JoinHandle<()>,
}

impl ImapServerHandle {
    /// Start a plaintext loopback IMAP server backed by `store`.
    pub async fn start(store: ShadowMailboxStore) -> std::io::Result<Self> {
        Self::start_with_tls(store, None).await
    }

    /// Start a loopback IMAP server with optional implicit TLS or STARTTLS support.
    pub async fn start_with_tls(
        store: ShadowMailboxStore,
        tls: Option<LoopbackTls>,
    ) -> std::io::Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let port = listener.local_addr()?.port();
        let shared = store.clone();
        let shared_tls = tls.clone();
        let task = tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let conn_store = shared.clone();
                let conn_tls = shared_tls.clone();
                tokio::spawn(async move {
                    let _ = handle_imap_client(stream, conn_store, conn_tls).await;
                });
            }
        });
        Ok(Self {
            port,
            store,
            tls,
            task,
        })
    }
}

impl Drop for ImapServerHandle {
    fn drop(&mut self) {
        self.task.abort();
    }
}

enum SessionExit {
    Done,
    UpgradeStartTls,
}

fn build_capability_list(profile: &ImapProfile, tls_active: bool) -> String {
    let mut caps = vec![
        "IMAP4rev1",
        "AUTH=PLAIN",
        "AUTH=ANONYMOUS",
        "SPECIAL-USE",
        "NAMESPACE",
        "LIST-STATUS",
        "ENABLE",
    ];
    if profile.enable_uidplus {
        caps.push("UIDPLUS");
    }
    if profile.enable_move {
        caps.push("MOVE");
    }
    if profile.enable_condstore {
        caps.push("CONDSTORE");
    }
    if profile.enable_qresync {
        caps.push("QRESYNC");
    }
    if profile.enable_utf8_accept {
        caps.push("UTF8=ACCEPT");
    }
    if profile.enable_idle {
        caps.push("IDLE");
    }
    if profile.enable_literal_plus {
        caps.push("LITERAL+");
    }
    if profile.enable_imap4rev2 {
        caps.push("IMAP4rev2");
    }
    if profile.enable_starttls && !profile.striptls_downgrade && !tls_active {
        caps.push("STARTTLS");
        if profile.require_auth {
            caps.push("LOGINDISABLED");
        }
    }
    caps.join(" ")
}

async fn handle_imap_client(
    stream: TcpStream,
    store: ShadowMailboxStore,
    tls: Option<LoopbackTls>,
) -> std::io::Result<()> {
    let initial_profile = store.profile();
    if initial_profile.implicit_tls {
        let Some(tls_cfg) = tls else {
            return Err(std::io::Error::other(
                "implicit_tls enabled without LoopbackTls configuration",
            ));
        };
        let tls_stream = tls_cfg.acceptor.accept(stream).await?;
        let mut buf_stream = BufReader::new(tls_stream);
        send_greeting(&mut buf_stream, &initial_profile, true).await?;
        let _ = run_session(&mut buf_stream, &store, true, false).await?;
        return Ok(());
    }

    let mut buf_stream = BufReader::new(stream);
    send_greeting(&mut buf_stream, &initial_profile, false).await?;
    let exit = run_session(&mut buf_stream, &store, false, tls.is_some()).await?;
    if matches!(exit, SessionExit::UpgradeStartTls) {
        let Some(tls_cfg) = tls else {
            return Err(std::io::Error::other(
                "STARTTLS requested without LoopbackTls configuration",
            ));
        };
        let raw_stream = buf_stream.into_inner();
        let tls_stream = tls_cfg.acceptor.accept(raw_stream).await?;
        let mut tls_buf = BufReader::new(tls_stream);
        let _ = run_session(&mut tls_buf, &store, true, false).await?;
    }
    Ok(())
}

async fn send_greeting<S: AsyncWrite + Unpin>(
    stream: &mut S,
    profile: &ImapProfile,
    tls_active: bool,
) -> std::io::Result<()> {
    let caps = build_capability_list(profile, tls_active);
    let greeting = format!("* OK [CAPABILITY {caps}] mail-conformance IMAP ready\r\n");
    stream.write_all(greeting.as_bytes()).await?;
    stream.flush().await?;
    Ok(())
}

async fn read_imap_command_line<S: AsyncBufRead + AsyncWrite + Unpin>(
    stream: &mut S,
) -> std::io::Result<Option<String>> {
    let mut line = String::new();
    let n = stream.read_line(&mut line).await?;
    if n == 0 {
        return Ok(None);
    }
    let mut full = line.trim_end_matches(['\r', '\n']).to_string();
    if full.is_empty() {
        return Ok(Some(full));
    }

    let is_append = split_first_token(&full)
        .and_then(|(_, rest)| split_first_token(rest))
        .is_some_and(|(cmd, _)| cmd.eq_ignore_ascii_case("APPEND"));
    if is_append {
        return Ok(Some(full));
    }

    for _ in 0..16 {
        let Some((prefix_end, literal_len, non_sync)) = parse_trailing_literal(&full) else {
            break;
        };
        if !non_sync {
            stream.write_all(b"+ Ready for literal data\r\n").await?;
            stream.flush().await?;
        }
        let mut lit_bytes = vec![0u8; literal_len];
        stream.read_exact(&mut lit_bytes).await?;
        let lit_text = String::from_utf8_lossy(&lit_bytes);
        full.truncate(prefix_end);
        full.push_str(&quote_imap(&lit_text));

        let mut cont = String::new();
        let read_cont = stream.read_line(&mut cont).await?;
        if read_cont == 0 {
            break;
        }
        full.push_str(cont.trim_end_matches(['\r', '\n']));
    }

    Ok(Some(full))
}

fn parse_trailing_literal(line: &str) -> Option<(usize, usize, bool)> {
    if !line.ends_with('}') {
        return None;
    }
    let open = line.rfind('{')?;
    if open > 0 {
        let prev = line.as_bytes()[open - 1];
        if !prev.is_ascii_whitespace() && prev != b'(' {
            return None;
        }
    }
    let spec = &line[open + 1..line.len() - 1];
    let non_sync = spec.ends_with('+');
    let digits = spec.trim_end_matches('+');
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let len = digits.parse::<usize>().ok()?;
    Some((open, len, non_sync))
}

async fn run_session<S: AsyncRead + AsyncWrite + Unpin>(
    stream: &mut BufReader<S>,
    store: &ShadowMailboxStore,
    tls_active: bool,
    has_tls: bool,
) -> std::io::Result<SessionExit> {
    let mut authenticated = false;
    let mut selected_folder: Option<String> = None;
    let mut selected_readonly = false;
    let mut utf8_enabled = false;
    let mut qresync_enabled = false;

    loop {
        let Some(trimmed) = read_imap_command_line(stream).await? else {
            break;
        };
        if trimmed.is_empty() {
            continue;
        }
        store.record_command(trimmed.clone());

        let Some((tag, rest)) = split_first_token(&trimmed) else {
            continue;
        };
        let Some((cmd_raw, args)) = split_first_token(rest) else {
            stream
                .write_all(format!("{tag} BAD missing command\r\n").as_bytes())
                .await?;
            stream.flush().await?;
            continue;
        };
        let cmd = cmd_raw.to_ascii_uppercase();
        let profile = store.profile();

        if profile.require_auth
            && !authenticated
            && !matches!(
                cmd.as_str(),
                "CAPABILITY" | "NOOP" | "LOGOUT" | "STARTTLS" | "LOGIN" | "AUTHENTICATE" | "ID"
            )
        {
            if cmd == "APPEND" {
                drain_non_sync_append_literal(stream, args).await?;
            }
            stream
                .write_all(format!("{tag} NO authentication required\r\n").as_bytes())
                .await?;
            stream.flush().await?;
            continue;
        }

        match cmd.as_str() {
            "CAPABILITY" => {
                let caps = build_capability_list(&profile, tls_active);
                stream
                    .write_all(
                        format!("* CAPABILITY {caps}\r\n{tag} OK CAPABILITY completed\r\n")
                            .as_bytes(),
                    )
                    .await?;
            }
            "ID" => {
                stream
                    .write_all(format!("* ID NIL\r\n{tag} OK ID completed\r\n").as_bytes())
                    .await?;
            }
            "STARTTLS" => {
                if tls_active {
                    stream
                        .write_all(format!("{tag} BAD TLS already active\r\n").as_bytes())
                        .await?;
                } else if !profile.enable_starttls || profile.striptls_downgrade || !has_tls {
                    stream
                        .write_all(format!("{tag} BAD STARTTLS not supported\r\n").as_bytes())
                        .await?;
                } else {
                    let mut resp = format!("{tag} OK Begin TLS negotiation now\r\n");
                    if profile.pre_tls_injection {
                        resp.push_str("* LIST (\\HasNoChildren) \"/\" \"INJECTED-PRE-TLS\"\r\n");
                    }
                    stream.write_all(resp.as_bytes()).await?;
                    stream.flush().await?;
                    return Ok(SessionExit::UpgradeStartTls);
                }
            }
            "NOOP" => {
                if let Some(ref folder_name) = selected_folder {
                    if let Some(folder) = store.folder_snapshot(folder_name) {
                        stream
                            .write_all(format!("* {} EXISTS\r\n", folder.messages.len()).as_bytes())
                            .await?;
                    }
                }
                stream
                    .write_all(format!("{tag} OK NOOP completed\r\n").as_bytes())
                    .await?;
            }
            "CHECK" => {
                stream
                    .write_all(format!("{tag} OK CHECK completed\r\n").as_bytes())
                    .await?;
            }
            "LOGOUT" => {
                stream
                    .write_all(
                        format!(
                            "* BYE mail-conformance logging out\r\n{tag} OK LOGOUT completed\r\n"
                        )
                        .as_bytes(),
                    )
                    .await?;
                stream.flush().await?;
                break;
            }
            "LOGIN" => {
                if profile.require_auth
                    && profile.enable_starttls
                    && !profile.striptls_downgrade
                    && !tls_active
                {
                    stream
                        .write_all(
                            format!(
                                "{tag} NO [PRIVACYREQUIRED] STARTTLS required before LOGIN\r\n"
                            )
                            .as_bytes(),
                        )
                        .await?;
                } else if profile.require_auth {
                    let tokens = parse_imap_tokens(args);
                    let user = tokens.first().map(String::as_str).unwrap_or("");
                    let pass = tokens.get(1).map(String::as_str).unwrap_or("");
                    if tokens.len() >= 2
                        && user == profile.expected_username
                        && pass == profile.expected_password
                    {
                        authenticated = true;
                        stream
                            .write_all(format!("{tag} OK LOGIN completed\r\n").as_bytes())
                            .await?;
                    } else {
                        stream
                            .write_all(
                                format!("{tag} NO [AUTHENTICATIONFAILED] invalid credentials\r\n")
                                    .as_bytes(),
                            )
                            .await?;
                    }
                } else {
                    authenticated = true;
                    stream
                        .write_all(format!("{tag} OK LOGIN completed\r\n").as_bytes())
                        .await?;
                }
            }
            "AUTHENTICATE" => {
                let parts: Vec<&str> = args.split_whitespace().collect();
                let mech = parts.first().copied().unwrap_or("").to_ascii_uppercase();
                let payload = if parts.len() < 2 {
                    stream.write_all(b"+ \r\n").await?;
                    stream.flush().await?;
                    let mut auth_line = String::new();
                    let read = stream.read_line(&mut auth_line).await?;
                    if read == 0 {
                        return Ok(SessionExit::Done);
                    }
                    let trimmed_auth = auth_line.trim().to_string();
                    if trimmed_auth == "*" {
                        stream
                            .write_all(format!("{tag} BAD AUTHENTICATE cancelled\r\n").as_bytes())
                            .await?;
                        stream.flush().await?;
                        continue;
                    }
                    trimmed_auth
                } else {
                    parts[1].trim().to_string()
                };

                if profile.require_auth {
                    if mech == "PLAIN" {
                        if verify_sasl_plain(&payload, &profile) {
                            authenticated = true;
                            stream
                                .write_all(
                                    format!("{tag} OK AUTHENTICATE completed\r\n").as_bytes(),
                                )
                                .await?;
                        } else {
                            stream
                                .write_all(
                                    format!(
                                        "{tag} NO [AUTHENTICATIONFAILED] invalid credentials\r\n"
                                    )
                                    .as_bytes(),
                                )
                                .await?;
                        }
                    } else {
                        stream
                            .write_all(
                                format!(
                                    "{tag} NO [AUTHENTICATIONFAILED] unsupported mechanism\r\n"
                                )
                                .as_bytes(),
                            )
                            .await?;
                    }
                } else {
                    authenticated = true;
                    stream
                        .write_all(format!("{tag} OK AUTHENTICATE completed\r\n").as_bytes())
                        .await?;
                }
            }
            "ENABLE" => {
                let mut enabled = Vec::new();
                for cap in args.split_whitespace() {
                    if cap.eq_ignore_ascii_case("CONDSTORE") && profile.enable_condstore {
                        if !enabled.contains(&"CONDSTORE") {
                            enabled.push("CONDSTORE");
                        }
                    } else if cap.eq_ignore_ascii_case("QRESYNC") && profile.enable_qresync {
                        qresync_enabled = true;
                        if !enabled.contains(&"QRESYNC") {
                            enabled.push("QRESYNC");
                        }
                    } else if cap.eq_ignore_ascii_case("UTF8=ACCEPT") && profile.enable_utf8_accept
                    {
                        utf8_enabled = true;
                        if !enabled.contains(&"UTF8=ACCEPT") {
                            enabled.push("UTF8=ACCEPT");
                        }
                    } else if cap.eq_ignore_ascii_case("IMAP4rev2")
                        && profile.enable_imap4rev2
                        && !enabled.contains(&"IMAP4rev2")
                    {
                        enabled.push("IMAP4rev2");
                    }
                }
                let resp = if enabled.is_empty() {
                    format!("* ENABLED\r\n{tag} OK ENABLE completed\r\n")
                } else {
                    format!(
                        "* ENABLED {}\r\n{tag} OK ENABLE completed\r\n",
                        enabled.join(" ")
                    )
                };
                stream.write_all(resp.as_bytes()).await?;
            }
            "NAMESPACE" => {
                let prefix = quote_imap(&profile.namespace_prefix);
                let delim = quote_imap(&profile.delimiter);
                stream
                    .write_all(
                        format!(
                            "* NAMESPACE (({prefix} {delim})) NIL NIL\r\n{tag} OK NAMESPACE completed\r\n"
                        )
                        .as_bytes(),
                    )
                    .await?;
            }
            "LIST" | "LSUB" => {
                handle_list(stream, store, &profile, tag, &cmd, args, utf8_enabled).await?;
            }
            "STATUS" => {
                handle_status(stream, store, &profile, tag, args, utf8_enabled).await?;
            }
            "SELECT" | "EXAMINE" => {
                if store.faults().take_bye_on_select() {
                    stream.write_all(b"* BYE Server restarting\r\n").await?;
                    stream.flush().await?;
                    return Ok(SessionExit::Done);
                }
                let tokens = parse_imap_tokens(args);
                let folder_name = tokens.first().map(String::as_str).unwrap_or("INBOX");
                if let Some(f) = store.folder_snapshot(folder_name) {
                    selected_folder = Some(f.name.clone());
                    selected_readonly = cmd == "EXAMINE";
                    let mode = if selected_readonly {
                        "READ-ONLY"
                    } else {
                        "READ-WRITE"
                    };
                    let is_nomodseq = is_folder_nomodseq(&profile, &f.name, folder_name);
                    let mut resp = format!(
                        "* {} EXISTS\r\n\
                         * 0 RECENT\r\n\
                         * FLAGS (\\Answered \\Flagged \\Deleted \\Seen \\Draft)\r\n\
                         * OK [PERMANENTFLAGS (\\Answered \\Flagged \\Deleted \\Seen \\Draft \\*)] Flags permitted\r\n\
                         * OK [UIDVALIDITY {}] UIDs valid\r\n\
                         * OK [UIDNEXT {}] Predicted next UID\r\n",
                        f.messages.len(),
                        f.uid_validity,
                        f.uid_next,
                    );
                    if is_nomodseq {
                        resp.push_str("* OK [NOMODSEQ] No mod-sequences\r\n");
                    } else {
                        resp.push_str(&format!(
                            "* OK [HIGHESTMODSEQ {}] Highest\r\n",
                            f.highest_modseq
                        ));
                    }
                    if let Some(ref alert_msg) = profile.send_alert_on_select {
                        resp.push_str(&format!("* OK [ALERT] {alert_msg}\r\n"));
                    }
                    if !is_nomodseq {
                        if let Some((q_uidv, q_modseq, known_uids)) = parse_select_qresync(args) {
                            let _ = qresync_enabled;
                            if q_uidv == f.uid_validity {
                                append_qresync_select_responses(
                                    &mut resp,
                                    &f,
                                    q_modseq,
                                    known_uids.as_deref(),
                                );
                            }
                        }
                    }
                    resp.push_str(&format!("{tag} OK [{mode}] {cmd} completed\r\n"));
                    stream.write_all(resp.as_bytes()).await?;
                } else {
                    stream
                        .write_all(format!("{tag} NO mailbox not found\r\n").as_bytes())
                        .await?;
                }
            }
            "CLOSE" => {
                if let Some(folder_name) = selected_folder.take() {
                    if !selected_readonly {
                        let _ = store.expunge(&folder_name, None);
                    }
                }
                selected_readonly = false;
                stream
                    .write_all(format!("{tag} OK CLOSE completed\r\n").as_bytes())
                    .await?;
            }
            "UNSELECT" => {
                if selected_folder.take().is_some() {
                    selected_readonly = false;
                    stream
                        .write_all(format!("{tag} OK UNSELECT completed\r\n").as_bytes())
                        .await?;
                } else {
                    stream
                        .write_all(format!("{tag} BAD no mailbox selected\r\n").as_bytes())
                        .await?;
                }
            }
            "CREATE" => {
                let tokens = parse_imap_tokens(args);
                let name = tokens.first().map(String::as_str).unwrap_or("");
                if !utf8_enabled && !name.is_ascii() {
                    stream
                        .write_all(
                            format!(
                                "{tag} BAD [CLIENTBUG] non-ASCII mailbox name requires UTF8=ACCEPT or mUTF-7\r\n"
                            )
                            .as_bytes(),
                        )
                        .await?;
                } else {
                    let canonical = if utf8_enabled {
                        name.to_string()
                    } else {
                        decode_mutf7(name)
                    };
                    if !canonical.is_empty() && store.create_folder(&canonical) {
                        stream
                            .write_all(format!("{tag} OK CREATE completed\r\n").as_bytes())
                            .await?;
                    } else {
                        stream
                            .write_all(format!("{tag} NO CREATE failed\r\n").as_bytes())
                            .await?;
                    }
                }
            }
            "DELETE" => {
                let tokens = parse_imap_tokens(args);
                let name = tokens.first().map(String::as_str).unwrap_or("");
                if !name.is_empty() && store.delete_folder(name) {
                    stream
                        .write_all(format!("{tag} OK DELETE completed\r\n").as_bytes())
                        .await?;
                } else {
                    stream
                        .write_all(format!("{tag} NO DELETE failed\r\n").as_bytes())
                        .await?;
                }
            }
            "RENAME" => {
                let tokens = parse_imap_tokens(args);
                let old_name = tokens.first().map(String::as_str).unwrap_or("");
                let new_name = tokens.get(1).map(String::as_str).unwrap_or("");
                let canonical_new = if !utf8_enabled && new_name.is_ascii() {
                    decode_mutf7(new_name)
                } else {
                    new_name.to_string()
                };
                if !old_name.is_empty()
                    && !canonical_new.is_empty()
                    && store.rename_folder(old_name, &canonical_new)
                {
                    stream
                        .write_all(format!("{tag} OK RENAME completed\r\n").as_bytes())
                        .await?;
                } else {
                    stream
                        .write_all(format!("{tag} NO RENAME failed\r\n").as_bytes())
                        .await?;
                }
            }
            "SUBSCRIBE" | "UNSUBSCRIBE" => {
                stream
                    .write_all(format!("{tag} OK {cmd} completed\r\n").as_bytes())
                    .await?;
            }
            "APPEND" => {
                let should_drop = handle_append(stream, store, &profile, tag, args).await?;
                if should_drop {
                    return Ok(SessionExit::Done);
                }
            }
            "EXPUNGE" => {
                if let Some(ref folder_name) = selected_folder {
                    if selected_readonly {
                        stream
                            .write_all(
                                format!("{tag} NO [READ-ONLY] mailbox is read-only\r\n").as_bytes(),
                            )
                            .await?;
                    } else {
                        let seqs = store.expunge(folder_name, None);
                        for seq in seqs {
                            stream
                                .write_all(format!("* {seq} EXPUNGE\r\n").as_bytes())
                                .await?;
                        }
                        stream
                            .write_all(format!("{tag} OK EXPUNGE completed\r\n").as_bytes())
                            .await?;
                    }
                } else {
                    stream
                        .write_all(format!("{tag} BAD no mailbox selected\r\n").as_bytes())
                        .await?;
                }
            }
            "IDLE" => {
                if !profile.enable_idle {
                    stream
                        .write_all(format!("{tag} BAD IDLE not supported\r\n").as_bytes())
                        .await?;
                } else {
                    let closed =
                        handle_idle(stream, store, selected_folder.as_deref(), tag).await?;
                    if closed {
                        return Ok(SessionExit::Done);
                    }
                }
            }
            "UID" => {
                let Some((sub_raw, sub_args)) = split_first_token(args) else {
                    stream
                        .write_all(format!("{tag} BAD missing UID subcommand\r\n").as_bytes())
                        .await?;
                    stream.flush().await?;
                    continue;
                };
                let sub = sub_raw.to_ascii_uppercase();
                let Some(ref folder_name) = selected_folder else {
                    stream
                        .write_all(format!("{tag} BAD no mailbox selected\r\n").as_bytes())
                        .await?;
                    stream.flush().await?;
                    continue;
                };
                match sub.as_str() {
                    "SEARCH" => {
                        handle_search(stream, store, &profile, folder_name, tag, sub_args, true)
                            .await?;
                    }
                    "FETCH" => {
                        if store.faults().should_disconnect_on_fetch() {
                            return Ok(SessionExit::Done);
                        }
                        let should_drop = handle_fetch(
                            stream,
                            store,
                            folder_name,
                            tag,
                            sub_args,
                            true,
                            selected_readonly,
                        )
                        .await?;
                        if should_drop {
                            return Ok(SessionExit::Done);
                        }
                    }
                    "STORE" => {
                        if selected_readonly {
                            stream
                                .write_all(
                                    format!("{tag} NO [READ-ONLY] mailbox is read-only\r\n")
                                        .as_bytes(),
                                )
                                .await?;
                        } else {
                            handle_store(stream, store, &profile, folder_name, tag, sub_args, true)
                                .await?;
                        }
                    }
                    "COPY" => {
                        handle_copy(stream, store, &profile, folder_name, tag, sub_args, true)
                            .await?;
                    }
                    "MOVE" => {
                        if !profile.enable_move {
                            stream
                                .write_all(format!("{tag} BAD MOVE not supported\r\n").as_bytes())
                                .await?;
                        } else if selected_readonly {
                            stream
                                .write_all(
                                    format!("{tag} NO [READ-ONLY] mailbox is read-only\r\n")
                                        .as_bytes(),
                                )
                                .await?;
                        } else {
                            handle_move(stream, store, &profile, folder_name, tag, sub_args, true)
                                .await?;
                        }
                    }
                    "EXPUNGE" => {
                        if !profile.enable_uidplus {
                            stream
                                .write_all(
                                    format!("{tag} BAD UIDPLUS not supported\r\n").as_bytes(),
                                )
                                .await?;
                        } else if selected_readonly {
                            stream
                                .write_all(
                                    format!("{tag} NO [READ-ONLY] mailbox is read-only\r\n")
                                        .as_bytes(),
                                )
                                .await?;
                        } else {
                            let uids = resolve_uid_set(store, folder_name, sub_args.trim(), true);
                            let seqs = store.expunge(folder_name, Some(&uids));
                            for seq in seqs {
                                stream
                                    .write_all(format!("* {seq} EXPUNGE\r\n").as_bytes())
                                    .await?;
                            }
                            stream
                                .write_all(format!("{tag} OK UID EXPUNGE completed\r\n").as_bytes())
                                .await?;
                        }
                    }
                    _ => {
                        stream
                            .write_all(format!("{tag} BAD unsupported UID {sub}\r\n").as_bytes())
                            .await?;
                    }
                }
            }
            "SEARCH" => {
                if let Some(ref folder_name) = selected_folder {
                    handle_search(stream, store, &profile, folder_name, tag, args, false).await?;
                } else {
                    stream
                        .write_all(format!("{tag} BAD no mailbox selected\r\n").as_bytes())
                        .await?;
                }
            }
            "FETCH" => {
                if let Some(ref folder_name) = selected_folder {
                    if store.faults().should_disconnect_on_fetch() {
                        return Ok(SessionExit::Done);
                    }
                    let should_drop = handle_fetch(
                        stream,
                        store,
                        folder_name,
                        tag,
                        args,
                        false,
                        selected_readonly,
                    )
                    .await?;
                    if should_drop {
                        return Ok(SessionExit::Done);
                    }
                } else {
                    stream
                        .write_all(format!("{tag} BAD no mailbox selected\r\n").as_bytes())
                        .await?;
                }
            }
            "STORE" => {
                if let Some(ref folder_name) = selected_folder {
                    if selected_readonly {
                        stream
                            .write_all(
                                format!("{tag} NO [READ-ONLY] mailbox is read-only\r\n").as_bytes(),
                            )
                            .await?;
                    } else {
                        handle_store(stream, store, &profile, folder_name, tag, args, false)
                            .await?;
                    }
                } else {
                    stream
                        .write_all(format!("{tag} BAD no mailbox selected\r\n").as_bytes())
                        .await?;
                }
            }
            "COPY" => {
                if let Some(ref folder_name) = selected_folder {
                    handle_copy(stream, store, &profile, folder_name, tag, args, false).await?;
                } else {
                    stream
                        .write_all(format!("{tag} BAD no mailbox selected\r\n").as_bytes())
                        .await?;
                }
            }
            "MOVE" => {
                if !profile.enable_move {
                    stream
                        .write_all(format!("{tag} BAD MOVE not supported\r\n").as_bytes())
                        .await?;
                } else if let Some(ref folder_name) = selected_folder {
                    if selected_readonly {
                        stream
                            .write_all(
                                format!("{tag} NO [READ-ONLY] mailbox is read-only\r\n").as_bytes(),
                            )
                            .await?;
                    } else {
                        handle_move(stream, store, &profile, folder_name, tag, args, false).await?;
                    }
                } else {
                    stream
                        .write_all(format!("{tag} BAD no mailbox selected\r\n").as_bytes())
                        .await?;
                }
            }
            _ => {
                stream
                    .write_all(format!("{tag} BAD unsupported command {cmd}\r\n").as_bytes())
                    .await?;
            }
        }
        stream.flush().await?;
    }

    Ok(SessionExit::Done)
}

fn verify_sasl_plain(b64_payload: &str, profile: &ImapProfile) -> bool {
    let Ok(decoded) = base64::engine::general_purpose::STANDARD.decode(b64_payload.trim()) else {
        return false;
    };
    let parts: Vec<&[u8]> = decoded.split(|&b| b == 0).collect();
    if parts.len() != 3 {
        return false;
    }
    let user = String::from_utf8_lossy(parts[1]);
    let pass = String::from_utf8_lossy(parts[2]);
    user == profile.expected_username && pass == profile.expected_password
}

fn is_folder_nomodseq(profile: &ImapProfile, canonical: &str, requested: &str) -> bool {
    !profile.enable_condstore
        || profile
            .nomodseq_folders
            .iter()
            .any(|nf| nf.eq_ignore_ascii_case(canonical) || nf.eq_ignore_ascii_case(requested))
}

fn wire_mailbox_name(name: &str, utf8_enabled: bool) -> String {
    if utf8_enabled {
        name.to_string()
    } else {
        encode_mutf7(name)
    }
}

async fn handle_list<W: AsyncWrite + Unpin>(
    writer: &mut W,
    store: &ShadowMailboxStore,
    profile: &ImapProfile,
    tag: &str,
    cmd: &str,
    args: &str,
    utf8_enabled: bool,
) -> std::io::Result<()> {
    let resp_cmd = if cmd == "LSUB" { "LSUB" } else { "LIST" };
    let delim_quoted = quote_imap(&profile.delimiter);
    let tokens = parse_imap_tokens(args);
    let reference = tokens.first().map(String::as_str).unwrap_or("");
    let pattern = tokens.get(1).map(String::as_str).unwrap_or("*");

    if tokens.len() >= 2 && reference.is_empty() && pattern.is_empty() {
        writer
            .write_all(
                format!(
                    "* {resp_cmd} (\\Noselect) {delim_quoted} \"\"\r\n{tag} OK {cmd} completed\r\n"
                )
                .as_bytes(),
            )
            .await?;
        return Ok(());
    }

    let only_special_use = args
        .trim_start()
        .to_ascii_uppercase()
        .starts_with("(SPECIAL-USE)");
    let status_items = parse_list_return_status(args);
    let effective_pattern = if reference.is_empty() {
        pattern.to_string()
    } else {
        format!("{reference}{pattern}")
    };
    let decoded_pattern = decode_mutf7(&effective_pattern);

    let folders = store.list_folders();
    for f in &folders {
        if only_special_use && f.special_use.is_none() {
            continue;
        }
        let wire_name = wire_mailbox_name(&f.name, utf8_enabled);
        let matched = matches_imap_pattern(&f.name, &effective_pattern, &profile.delimiter)
            || matches_imap_pattern(&f.name, &decoded_pattern, &profile.delimiter)
            || matches_imap_pattern(&wire_name, &effective_pattern, &profile.delimiter);
        if !matched {
            continue;
        }
        let child_prefix = format!("{}{}", f.name, profile.delimiter);
        let has_children = folders
            .iter()
            .any(|other| other.name != f.name && other.name.starts_with(&child_prefix));
        let branch_attr = if has_children {
            "\\HasChildren"
        } else {
            "\\HasNoChildren"
        };
        let attrs = match f.special_use {
            Some(su) => format!("{branch_attr} {}", su.imap_attr()),
            None => branch_attr.to_string(),
        };
        writer
            .write_all(
                format!(
                    "* {resp_cmd} ({attrs}) {delim_quoted} {}\r\n",
                    quote_imap(&wire_name)
                )
                .as_bytes(),
            )
            .await?;

        if let Some(ref requested_items) = status_items {
            let status_str = format_status_items(f, profile, &f.name, requested_items);
            writer
                .write_all(
                    format!("* STATUS {} ({status_str})\r\n", quote_imap(&wire_name)).as_bytes(),
                )
                .await?;
        }
    }
    writer
        .write_all(format!("{tag} OK {cmd} completed\r\n").as_bytes())
        .await?;
    Ok(())
}

fn parse_list_return_status(args: &str) -> Option<Vec<String>> {
    let upper = args.to_ascii_uppercase();
    let ret_pos = upper.find("RETURN")?;
    let after_ret = &upper[ret_pos + "RETURN".len()..];
    let status_pos = after_ret.find("STATUS")?;
    let after_status = &after_ret[status_pos + "STATUS".len()..];
    if let (Some(open), Some(close)) = (after_status.find('('), after_status.find(')')) {
        if close > open {
            let items: Vec<String> = after_status[open + 1..close]
                .split_whitespace()
                .map(ToString::to_string)
                .collect();
            if !items.is_empty() {
                return Some(items);
            }
        }
    }
    Some(vec![
        "MESSAGES".to_string(),
        "UNSEEN".to_string(),
        "UIDNEXT".to_string(),
        "UIDVALIDITY".to_string(),
    ])
}

async fn handle_status<W: AsyncWrite + Unpin>(
    writer: &mut W,
    store: &ShadowMailboxStore,
    profile: &ImapProfile,
    tag: &str,
    args: &str,
    utf8_enabled: bool,
) -> std::io::Result<()> {
    let tokens = parse_imap_tokens(args);
    let folder_name = tokens.first().map(String::as_str).unwrap_or("INBOX");
    if let Some(f) = store.folder_snapshot(folder_name) {
        let requested = extract_status_item_list(args);
        let status_str = format_status_items(&f, profile, folder_name, &requested);
        let wire_name = wire_mailbox_name(&f.name, utf8_enabled);
        writer
            .write_all(
                format!(
                    "* STATUS {} ({status_str})\r\n{tag} OK STATUS completed\r\n",
                    quote_imap(&wire_name)
                )
                .as_bytes(),
            )
            .await?;
    } else {
        writer
            .write_all(format!("{tag} NO mailbox not found\r\n").as_bytes())
            .await?;
    }
    Ok(())
}

fn extract_status_item_list(args: &str) -> Vec<String> {
    if let (Some(open), Some(close)) = (args.rfind('('), args.rfind(')')) {
        if close > open {
            return args[open + 1..close]
                .split_whitespace()
                .map(|s| s.to_ascii_uppercase())
                .collect();
        }
    }
    let upper = args.to_ascii_uppercase();
    let mut out = Vec::new();
    for key in [
        "MESSAGES",
        "RECENT",
        "UIDNEXT",
        "UIDVALIDITY",
        "UNSEEN",
        "HIGHESTMODSEQ",
    ] {
        if upper.contains(key) {
            out.push(key.to_string());
        }
    }
    out
}

fn format_status_items(
    f: &MailboxFolder,
    profile: &ImapProfile,
    requested_name: &str,
    requested: &[String],
) -> String {
    let is_nomodseq = is_folder_nomodseq(profile, &f.name, requested_name);
    let mut items = Vec::new();
    for key in requested {
        match key.as_str() {
            "MESSAGES" => items.push(format!("MESSAGES {}", f.messages.len())),
            "RECENT" => items.push("RECENT 0".to_string()),
            "UIDNEXT" => items.push(format!("UIDNEXT {}", f.uid_next)),
            "UIDVALIDITY" => items.push(format!("UIDVALIDITY {}", f.uid_validity)),
            "UNSEEN" => items.push(format!("UNSEEN {}", count_unseen(f))),
            "HIGHESTMODSEQ" => {
                let hms = if is_nomodseq { 0 } else { f.highest_modseq };
                items.push(format!("HIGHESTMODSEQ {hms}"));
            }
            _ => {}
        }
    }
    items.join(" ")
}

fn parse_select_qresync(args: &str) -> Option<(u32, u64, Option<String>)> {
    let rest = skip_first_imap_arg(args)?;
    let upper = rest.to_ascii_uppercase();
    let pos = upper.find("QRESYNC")?;
    let after = &rest[pos + "QRESYNC".len()..];
    let open = after.find('(')?;
    let inner_start = open + 1;
    let mut depth = 1usize;
    let mut inner_end = None;
    for (idx, ch) in after[inner_start..].char_indices() {
        if ch == '(' {
            depth += 1;
        } else if ch == ')' {
            depth -= 1;
            if depth == 0 {
                inner_end = Some(inner_start + idx);
                break;
            }
        }
    }
    let end = inner_end?;
    let inner = &after[inner_start..end];
    let tokens = parse_imap_tokens(inner);
    let uidv = tokens.first()?.parse::<u32>().ok()?;
    let modseq = tokens.get(1)?.parse::<u64>().ok()?;
    let known_uids = tokens.get(2).cloned();
    Some((uidv, modseq, known_uids))
}

fn skip_first_imap_arg(input: &str) -> Option<&str> {
    let s = input.trim_start();
    if s.is_empty() {
        return None;
    }
    if let Some(rest) = s.strip_prefix('"') {
        let mut escaped = false;
        for (idx, ch) in rest.char_indices() {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                return Some(rest[idx + 1..].trim_start());
            }
        }
        None
    } else if let Some(pos) = s.find(|c: char| c.is_ascii_whitespace()) {
        Some(s[pos..].trim_start())
    } else {
        None
    }
}

fn append_qresync_select_responses(
    resp: &mut String,
    folder: &MailboxFolder,
    since_modseq: u64,
    known_uids: Option<&str>,
) {
    let max_known_uid = folder
        .messages
        .iter()
        .map(|m| m.uid)
        .chain(folder.vanished.iter().map(|&(_, uid)| uid))
        .max()
        .unwrap_or(0);
    let known_ranges = known_uids.map(|s| parse_sequence_ranges(s, max_known_uid));

    let mut vanished_uids = BTreeSet::new();
    for &(ms, uid) in &folder.vanished {
        if ms > since_modseq {
            let in_known = known_ranges
                .as_ref()
                .is_none_or(|ranges| ranges.iter().any(|&(lo, hi)| uid >= lo && uid <= hi));
            if in_known {
                vanished_uids.insert(uid);
            }
        }
    }
    if !vanished_uids.is_empty() {
        let csv: Vec<String> = vanished_uids.iter().map(ToString::to_string).collect();
        resp.push_str(&format!("* VANISHED (EARLIER) {}\r\n", csv.join(",")));
    }

    for (idx, msg) in folder.messages.iter().enumerate() {
        if msg.modseq > since_modseq {
            let seq = idx + 1;
            let flags: Vec<&str> = msg.flags.iter().map(String::as_str).collect();
            resp.push_str(&format!(
                "* {seq} FETCH (UID {} FLAGS ({}) MODSEQ ({}))\r\n",
                msg.uid,
                flags.join(" "),
                msg.modseq
            ));
        }
    }
}

async fn handle_idle<S: AsyncBufRead + AsyncWrite + Unpin>(
    stream: &mut S,
    store: &ShadowMailboxStore,
    selected_folder: Option<&str>,
    tag: &str,
) -> std::io::Result<bool> {
    let mut idle_rx = store.subscribe_idle();
    stream.write_all(b"+ idling\r\n").await?;
    stream.flush().await?;
    let mut idle_line = String::new();

    loop {
        tokio::select! {
            read_res = stream.read_line(&mut idle_line) => {
                let read = read_res?;
                if read == 0 {
                    return Ok(true);
                }
                let is_done = idle_line.trim().eq_ignore_ascii_case("DONE");
                idle_line.clear();
                if is_done {
                    break;
                }
            }
            recv_res = idle_rx.recv() => {
                match recv_res {
                    Ok(changed_folder) => {
                        if let Some(sel) = selected_folder {
                            let same = sel.eq_ignore_ascii_case(&changed_folder)
                                || decode_mutf7(&changed_folder).eq_ignore_ascii_case(sel);
                            if same {
                                if let Some(folder) = store.folder_snapshot(sel) {
                                    stream
                                        .write_all(
                                            format!("* {} EXISTS\r\n", folder.messages.len())
                                                .as_bytes(),
                                        )
                                        .await?;
                                    stream.flush().await?;
                                }
                            }
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                        if let Some(sel) = selected_folder {
                            if let Some(folder) = store.folder_snapshot(sel) {
                                stream
                                    .write_all(
                                        format!("* {} EXISTS\r\n", folder.messages.len())
                                            .as_bytes(),
                                    )
                                    .await?;
                                stream.flush().await?;
                            }
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => {
                        break;
                    }
                }
            }
        }
    }

    stream
        .write_all(format!("{tag} OK IDLE terminated\r\n").as_bytes())
        .await?;
    Ok(false)
}

async fn drain_non_sync_append_literal<S: AsyncBufRead + Unpin>(
    stream: &mut S,
    args: &str,
) -> std::io::Result<()> {
    let Some(open_brace) = args.rfind('{') else {
        return Ok(());
    };
    let Some(close_brace) = args[open_brace..].find('}') else {
        return Ok(());
    };
    let literal_spec = &args[open_brace + 1..open_brace + close_brace];
    if !literal_spec.ends_with('+') {
        return Ok(());
    }
    let Ok(literal_len) = literal_spec.trim_end_matches('+').parse::<usize>() else {
        return Ok(());
    };
    let mut raw = vec![0u8; literal_len];
    stream.read_exact(&mut raw).await?;
    let mut tail = String::new();
    let _ = stream.read_line(&mut tail).await?;
    Ok(())
}

async fn handle_append<S: AsyncBufRead + AsyncWrite + Unpin>(
    stream: &mut S,
    store: &ShadowMailboxStore,
    profile: &ImapProfile,
    tag: &str,
    args: &str,
) -> std::io::Result<bool> {
    let Some(open_brace) = args.rfind('{') else {
        stream
            .write_all(format!("{tag} BAD APPEND requires literal\r\n").as_bytes())
            .await?;
        return Ok(false);
    };
    let Some(close_brace) = args[open_brace..].find('}') else {
        stream
            .write_all(format!("{tag} BAD malformed APPEND literal\r\n").as_bytes())
            .await?;
        return Ok(false);
    };
    let literal_spec = &args[open_brace + 1..open_brace + close_brace];
    let non_sync = literal_spec.ends_with('+');
    let len_str = literal_spec.trim_end_matches('+');
    let Ok(literal_len) = len_str.parse::<usize>() else {
        stream
            .write_all(format!("{tag} BAD invalid APPEND literal size\r\n").as_bytes())
            .await?;
        return Ok(false);
    };

    let prefix = args[..open_brace].trim();
    let tokens = parse_imap_tokens(prefix);
    let folder = tokens.first().map(String::as_str).unwrap_or("Drafts");
    let internal_date = tokens
        .get(1)
        .map(String::as_str)
        .unwrap_or("15-Dec-2026 12:00:00 +0000");
    let flags = skip_first_imap_arg(prefix)
        .and_then(extract_optional_paren_flags)
        .unwrap_or_default();

    if !non_sync {
        stream.write_all(b"+ Ready for literal data\r\n").await?;
        stream.flush().await?;
    }
    let mut raw = vec![0u8; literal_len];
    stream.read_exact(&mut raw).await?;
    let mut tail = String::new();
    let _ = stream.read_line(&mut tail).await?;

    if store.faults().take_overquota() {
        stream
            .write_all(format!("{tag} NO [OVERQUOTA] Mailbox quota exceeded\r\n").as_bytes())
            .await?;
        return Ok(false);
    }

    let flag_refs: Vec<&str> = flags.iter().map(String::as_str).collect();
    if let Some(uid) = store.deliver(folder, raw, &flag_refs, internal_date) {
        if store.faults().take_drop_after_append() {
            return Ok(true);
        }
        if profile.enable_uidplus {
            let validity = store
                .folder_snapshot(folder)
                .map(|f| f.uid_validity)
                .unwrap_or(1000);
            stream
                .write_all(
                    format!("{tag} OK [APPENDUID {validity} {uid}] APPEND completed\r\n")
                        .as_bytes(),
                )
                .await?;
        } else {
            stream
                .write_all(format!("{tag} OK APPEND completed\r\n").as_bytes())
                .await?;
        }
    } else {
        stream
            .write_all(format!("{tag} NO [TRYCREATE] mailbox not found\r\n").as_bytes())
            .await?;
    }
    Ok(false)
}

async fn handle_search<W: AsyncWrite + Unpin>(
    writer: &mut W,
    store: &ShadowMailboxStore,
    profile: &ImapProfile,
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
    let tokens = tokenize_search(args);
    if profile.badcharset_utf8 && search_requests_utf8(&tokens) {
        writer
            .write_all(
                format!("{tag} NO [BADCHARSET (US-ASCII)] Unsupported charset\r\n").as_bytes(),
            )
            .await?;
        return Ok(());
    }
    let expr = parse_search_expr(&tokens);
    let mut matches = Vec::new();
    for (idx, msg) in folder.messages.iter().enumerate() {
        let seq = (idx + 1) as u32;
        if eval_search_expr(&expr, msg, seq, &folder) {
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

async fn handle_fetch<W: AsyncWrite + Unpin>(
    writer: &mut W,
    store: &ShadowMailboxStore,
    folder_name: &str,
    tag: &str,
    args: &str,
    by_uid: bool,
    selected_readonly: bool,
) -> std::io::Result<bool> {
    let Some((set_str, items_raw)) = split_first_token(args) else {
        writer
            .write_all(format!("{tag} BAD missing FETCH arguments\r\n").as_bytes())
            .await?;
        return Ok(false);
    };
    let Some(folder) = store.folder_snapshot(folder_name) else {
        writer
            .write_all(format!("{tag} NO mailbox not found\r\n").as_bytes())
            .await?;
        return Ok(false);
    };
    let (items_part, changed_since, want_vanished) = split_fetch_modifiers(items_raw);
    let items = expand_fetch_items(items_part);
    let target_uids = resolve_uid_set(store, folder_name, set_str, by_uid);
    let expunge_mid_fetch = store.faults().take_expunge_during_fetch();
    let partial_limit = store.faults().take_partial_fetch_limit();

    let mut full_buf = Vec::new();

    if want_vanished && by_uid {
        if let Some(since) = changed_since {
            let max_uid = folder
                .messages
                .iter()
                .map(|m| m.uid)
                .chain(folder.vanished.iter().map(|&(_, u)| u))
                .max()
                .unwrap_or(0);
            let ranges = parse_sequence_ranges(set_str, max_uid);
            let mut vanished = BTreeSet::new();
            for &(ms, uid) in &folder.vanished {
                if ms > since && ranges.iter().any(|&(lo, hi)| uid >= lo && uid <= hi) {
                    vanished.insert(uid);
                }
            }
            if !vanished.is_empty() {
                let csv: Vec<String> = vanished.iter().map(ToString::to_string).collect();
                full_buf.extend_from_slice(
                    format!("* VANISHED (EARLIER) {}\r\n", csv.join(",")).as_bytes(),
                );
            }
        }
    }

    let items_set_seen = items.iter().any(|item| fetch_item_sets_seen(item));
    let mut matched_count = 0usize;
    let mut expunged_mid = false;

    for (idx, msg) in folder.messages.iter().enumerate() {
        if !target_uids.contains(&msg.uid) {
            continue;
        }
        if let Some(since) = changed_since {
            if msg.modseq <= since {
                continue;
            }
        }

        if expunge_mid_fetch
            && !expunged_mid
            && matched_count == 0
            && store.expunge_seq(folder_name, 1).is_some()
        {
            full_buf.extend_from_slice(b"* 1 EXPUNGE\r\n");
            expunged_mid = true;
            store.faults().mark_expunge_during_fetch_fired();
        }
        matched_count += 1;

        let mut effective_flags: Vec<String> = msg.flags.iter().cloned().collect();
        let mut effective_modseq = msg.modseq;
        if items_set_seen && !selected_readonly {
            let already_seen = msg.flags.iter().any(|f| f.eq_ignore_ascii_case("\\Seen"));
            if !already_seen {
                let updated = store.update_flags(
                    folder_name,
                    &[msg.uid],
                    FlagUpdateMode::Add,
                    &["\\Seen".to_string()],
                );
                if let Some((_, _, new_flags, new_modseq)) = updated.into_iter().next() {
                    effective_flags = new_flags;
                    effective_modseq = new_modseq;
                } else {
                    effective_flags.push("\\Seen".to_string());
                }
            }
        }

        let seq = if expunged_mid { idx } else { idx + 1 };
        let mut resp = Vec::new();
        resp.extend_from_slice(format!("* {seq} FETCH (").as_bytes());
        let mut first = true;
        let mut wrote_uid = false;
        let mut wrote_modseq = false;

        for item in &items {
            let (base_item, partial) = split_partial_octet(item);
            let upper = base_item.to_ascii_uppercase();
            if upper == "UID" {
                wrote_uid = true;
                push_sep(&mut resp, &mut first);
                resp.extend_from_slice(format!("UID {}", msg.uid).as_bytes());
            } else if upper == "MODSEQ" {
                wrote_modseq = true;
                push_sep(&mut resp, &mut first);
                resp.extend_from_slice(format!("MODSEQ ({effective_modseq})").as_bytes());
            } else if upper == "FLAGS" {
                push_sep(&mut resp, &mut first);
                resp.extend_from_slice(format!("FLAGS ({})", effective_flags.join(" ")).as_bytes());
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
                resp.extend_from_slice(
                    format!("ENVELOPE {}", format_envelope_raw(&msg.raw)).as_bytes(),
                );
            } else if upper == "BODYSTRUCTURE" || upper == "BODY" {
                push_sep(&mut resp, &mut first);
                let extended = upper == "BODYSTRUCTURE";
                let parsed = parse_mime_part(&msg.raw, 0);
                let bs = format_bodystructure(&parsed, extended);
                resp.extend_from_slice(format!("{upper} {bs}").as_bytes());
            } else if upper == "RFC822" {
                let bytes = apply_partial(&msg.raw, partial);
                push_sep(&mut resp, &mut first);
                resp.extend_from_slice(format!("RFC822 {{{}}}\r\n", bytes.len()).as_bytes());
                resp.extend_from_slice(&bytes);
            } else if upper == "RFC822.HEADER" {
                let header_bytes = extract_raw_headers(&msg.raw);
                let bytes = apply_partial(&header_bytes, partial);
                push_sep(&mut resp, &mut first);
                resp.extend_from_slice(format!("RFC822.HEADER {{{}}}\r\n", bytes.len()).as_bytes());
                resp.extend_from_slice(&bytes);
            } else if upper == "RFC822.TEXT" {
                let body_bytes = extract_raw_body(&msg.raw);
                let bytes = apply_partial(&body_bytes, partial);
                push_sep(&mut resp, &mut first);
                resp.extend_from_slice(format!("RFC822.TEXT {{{}}}\r\n", bytes.len()).as_bytes());
                resp.extend_from_slice(&bytes);
            } else if upper.starts_with("BODY.PEEK[") || upper.starts_with("BODY[") {
                if let (Some(open), Some(close)) = (base_item.find('['), base_item.rfind(']')) {
                    if close >= open {
                        let section_raw = &base_item[open + 1..close];
                        let data = fetch_body_section(&msg.raw, section_raw);
                        let bytes = apply_partial(&data, partial);
                        let bracket_part = &base_item[open..=close];
                        let label = match partial {
                            Some((offset, _)) => format!("BODY{bracket_part}<{offset}>"),
                            None => format!("BODY{bracket_part}"),
                        };
                        push_sep(&mut resp, &mut first);
                        resp.extend_from_slice(
                            format!("{label} {{{}}}\r\n", bytes.len()).as_bytes(),
                        );
                        resp.extend_from_slice(&bytes);
                    }
                }
            }
        }

        if by_uid && !wrote_uid {
            push_sep(&mut resp, &mut first);
            resp.extend_from_slice(format!("UID {}", msg.uid).as_bytes());
        }
        if changed_since.is_some() && !wrote_modseq {
            push_sep(&mut resp, &mut first);
            resp.extend_from_slice(format!("MODSEQ ({effective_modseq})").as_bytes());
        }
        resp.extend_from_slice(b")\r\n");
        full_buf.extend_from_slice(&resp);
    }

    full_buf.extend_from_slice(format!("{tag} OK FETCH completed\r\n").as_bytes());

    if let Some(limit) = partial_limit {
        let cut = limit.min(full_buf.len());
        writer.write_all(&full_buf[..cut]).await?;
        writer.flush().await?;
        return Ok(true);
    }

    writer.write_all(&full_buf).await?;
    Ok(false)
}

fn fetch_item_sets_seen(item: &str) -> bool {
    let (base, _) = split_partial_octet(item);
    let upper = base.to_ascii_uppercase();
    if upper == "RFC822" || upper == "RFC822.TEXT" {
        return true;
    }
    upper.starts_with("BODY[") && !upper.starts_with("BODY.PEEK[")
}

fn split_partial_octet(item: &str) -> (&str, Option<(usize, usize)>) {
    let trimmed = item.trim();
    if !trimmed.ends_with('>') {
        return (trimmed, None);
    }
    let Some(lt) = trimmed.rfind('<') else {
        return (trimmed, None);
    };
    if let Some(bracket_end) = trimmed.rfind(']') {
        if lt < bracket_end {
            return (trimmed, None);
        }
    }
    let spec = &trimmed[lt + 1..trimmed.len() - 1];
    let Some((off_s, len_s)) = spec.split_once('.') else {
        return (trimmed, None);
    };
    let (Ok(offset), Ok(count)) = (off_s.parse::<usize>(), len_s.parse::<usize>()) else {
        return (trimmed, None);
    };
    (&trimmed[..lt], Some((offset, count)))
}

fn apply_partial(data: &[u8], partial: Option<(usize, usize)>) -> Vec<u8> {
    match partial {
        Some((offset, count)) => {
            let start = offset.min(data.len());
            let end = start.saturating_add(count).min(data.len());
            data[start..end].to_vec()
        }
        None => data.to_vec(),
    }
}

fn fetch_body_section(raw: &[u8], section_raw: &str) -> Vec<u8> {
    let section = section_raw.trim();
    let upper = section.to_ascii_uppercase();
    if upper.is_empty() {
        return raw.to_vec();
    }
    if upper == "HEADER" {
        return extract_raw_headers(raw);
    }
    if upper == "TEXT" {
        return extract_raw_body(raw);
    }
    if upper.starts_with("HEADER.FIELDS.NOT") {
        let fields = extract_header_fields_list(section);
        return filter_raw_headers(raw, &fields, true);
    }
    if upper.starts_with("HEADER.FIELDS") {
        let fields = extract_header_fields_list(section);
        return filter_raw_headers(raw, &fields, false);
    }

    let root = parse_mime_part(raw, 0);
    let parts: Vec<&str> = section.split('.').collect();
    let mut nums = Vec::new();
    let mut suffix = "";
    for (idx, p) in parts.iter().enumerate() {
        if let Ok(n) = p.parse::<usize>() {
            nums.push(n);
        } else {
            suffix = &section[parts[..idx].iter().map(|s| s.len() + 1).sum::<usize>()..];
            break;
        }
    }
    let Some(target) = resolve_mime_section(&root, &nums) else {
        return Vec::new();
    };
    let suffix_upper = suffix.to_ascii_uppercase();
    if suffix_upper == "MIME" {
        extract_raw_headers(&target.raw)
    } else if suffix_upper == "HEADER" {
        extract_raw_headers(&target.body)
    } else if suffix_upper == "TEXT" {
        extract_raw_body(&target.body)
    } else if suffix_upper.starts_with("HEADER.FIELDS.NOT") {
        let fields = extract_header_fields_list(suffix);
        filter_raw_headers(&target.body, &fields, true)
    } else if suffix_upper.starts_with("HEADER.FIELDS") {
        let fields = extract_header_fields_list(suffix);
        filter_raw_headers(&target.body, &fields, false)
    } else {
        target.body.clone()
    }
}

fn resolve_mime_section<'a>(part: &'a MimePart, path: &[usize]) -> Option<&'a MimePart> {
    if path.is_empty() {
        return Some(part);
    }
    let first = path[0];
    if first == 0 {
        return None;
    }
    if part.media_type.eq_ignore_ascii_case("MULTIPART") {
        let child = part.children.get(first - 1)?;
        resolve_mime_section(child, &path[1..])
    } else if part.media_type.eq_ignore_ascii_case("MESSAGE")
        && part.media_subtype.eq_ignore_ascii_case("RFC822")
    {
        if let Some(ref embedded) = part.embedded {
            resolve_mime_section(embedded, path)
        } else {
            None
        }
    } else if path == [1] {
        Some(part)
    } else {
        None
    }
}

async fn handle_store<W: AsyncWrite + Unpin>(
    writer: &mut W,
    store: &ShadowMailboxStore,
    profile: &ImapProfile,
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
    let (unchanged_since, after_mod) = split_unchangedsince(rest);
    let Some((op_raw, flags_raw)) = split_first_token(after_mod) else {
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
    let (updated, modified_rejected) =
        store.update_flags_conditional(folder_name, &target_uids, mode, &flags, unchanged_since);

    if !silent {
        for (seq, uid, new_flags, modseq) in updated {
            if profile.enable_condstore {
                writer
                    .write_all(
                        format!(
                            "* {seq} FETCH (UID {uid} FLAGS ({}) MODSEQ ({modseq}))\r\n",
                            new_flags.join(" ")
                        )
                        .as_bytes(),
                    )
                    .await?;
            } else {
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
    } else if unchanged_since.is_some() && profile.enable_condstore {
        for (seq, uid, _, modseq) in updated {
            writer
                .write_all(format!("* {seq} FETCH (UID {uid} MODSEQ ({modseq}))\r\n").as_bytes())
                .await?;
        }
    }

    if !modified_rejected.is_empty() {
        let csv: Vec<String> = modified_rejected.iter().map(ToString::to_string).collect();
        writer
            .write_all(
                format!("{tag} OK [MODIFIED {}] STORE completed\r\n", csv.join(",")).as_bytes(),
            )
            .await?;
    } else {
        writer
            .write_all(format!("{tag} OK STORE completed\r\n").as_bytes())
            .await?;
    }
    Ok(())
}

fn split_unchangedsince(rest: &str) -> (Option<u64>, &str) {
    let trimmed = rest.trim_start();
    if !trimmed.starts_with('(') {
        return (None, trimmed);
    }
    let Some(close) = trimmed.find(')') else {
        return (None, trimmed);
    };
    let inner = trimmed[1..close].trim();
    let upper = inner.to_ascii_uppercase();
    if let Some(pos) = upper.find("UNCHANGEDSINCE") {
        let after = inner[pos + "UNCHANGEDSINCE".len()..].trim();
        let num = after
            .split(|c: char| !c.is_ascii_digit())
            .next()
            .and_then(|d| d.parse::<u64>().ok());
        return (num, trimmed[close + 1..].trim_start());
    }
    (None, trimmed)
}

async fn handle_copy<W: AsyncWrite + Unpin>(
    writer: &mut W,
    store: &ShadowMailboxStore,
    profile: &ImapProfile,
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
    if store.faults().take_overquota() {
        writer
            .write_all(format!("{tag} NO [OVERQUOTA] Mailbox quota exceeded\r\n").as_bytes())
            .await?;
        return Ok(());
    }
    let tokens = parse_imap_tokens(dst_raw);
    let dst = tokens.first().map(String::as_str).unwrap_or("");
    let uids = resolve_uid_set(store, folder_name, set_str, by_uid);
    if let Some((dst_validity, src_uids, dst_uids)) = store.copy_messages(folder_name, &uids, dst) {
        if profile.enable_uidplus && !src_uids.is_empty() {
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

async fn handle_move<W: AsyncWrite + Unpin>(
    writer: &mut W,
    store: &ShadowMailboxStore,
    profile: &ImapProfile,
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
        if profile.enable_uidplus && !moved.src_uids.is_empty() {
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

fn split_fetch_modifiers(items_raw: &str) -> (&str, Option<u64>, bool) {
    let upper = items_raw.to_ascii_uppercase();
    let Some(pos) = upper.find("(CHANGEDSINCE") else {
        return (items_raw, None, false);
    };
    let mod_block = &items_raw[pos..];
    let rest = &items_raw[pos + "(CHANGEDSINCE".len()..];
    let modseq = rest
        .trim_start()
        .split(|c: char| !c.is_ascii_digit())
        .next()
        .and_then(|digits| digits.parse::<u64>().ok());
    let want_vanished = mod_block.to_ascii_uppercase().contains("VANISHED");
    (items_raw[..pos].trim_end(), modseq, want_vanished)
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

#[derive(Debug, Clone)]
enum SearchToken {
    LParen,
    RParen,
    Word(String),
}

fn tokenize_search(input: &str) -> Vec<SearchToken> {
    let mut out = Vec::new();
    let mut chars = input.chars().peekable();
    while let Some(&c) = chars.peek() {
        if c.is_ascii_whitespace() {
            chars.next();
            continue;
        }
        if c == '(' {
            chars.next();
            out.push(SearchToken::LParen);
        } else if c == ')' {
            chars.next();
            out.push(SearchToken::RParen);
        } else if c == '"' {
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
            out.push(SearchToken::Word(val));
        } else {
            let mut val = String::new();
            while let Some(&ch) = chars.peek() {
                if ch.is_ascii_whitespace() || ch == '(' || ch == ')' {
                    break;
                }
                val.push(ch);
                chars.next();
            }
            out.push(SearchToken::Word(val));
        }
    }
    out
}

fn search_requests_utf8(tokens: &[SearchToken]) -> bool {
    for i in 0..tokens.len() {
        if let SearchToken::Word(ref w) = tokens[i] {
            if w.eq_ignore_ascii_case("CHARSET") {
                if let Some(SearchToken::Word(ref cs)) = tokens.get(i + 1) {
                    if cs.eq_ignore_ascii_case("UTF-8") || cs.eq_ignore_ascii_case("UTF8") {
                        return true;
                    }
                }
            }
        }
    }
    false
}

#[derive(Debug, Clone)]
enum SearchExpr {
    And(Vec<SearchExpr>),
    Or(Box<SearchExpr>, Box<SearchExpr>),
    Not(Box<SearchExpr>),
    All,
    HasFlag(String),
    NotFlag(String),
    Uid(String),
    Seq(String),
    Header(String, String),
    Text(String),
    Body(String),
    Larger(usize),
    Smaller(usize),
    Since(NaiveDate),
    Before(NaiveDate),
    On(NaiveDate),
    SentSince(NaiveDate),
    SentBefore(NaiveDate),
    SentOn(NaiveDate),
}

fn parse_search_expr(tokens: &[SearchToken]) -> SearchExpr {
    let mut pos = 0usize;
    if let Some(SearchToken::Word(ref w)) = tokens.get(pos) {
        if w.eq_ignore_ascii_case("CHARSET") {
            pos = (pos + 2).min(tokens.len());
        }
    }
    parse_search_and(tokens, &mut pos)
}

fn parse_search_and(tokens: &[SearchToken], pos: &mut usize) -> SearchExpr {
    let mut items = Vec::new();
    while *pos < tokens.len() {
        if matches!(tokens[*pos], SearchToken::RParen) {
            break;
        }
        items.push(parse_search_key(tokens, pos));
    }
    if items.len() == 1 {
        items.into_iter().next().unwrap_or(SearchExpr::All)
    } else {
        SearchExpr::And(items)
    }
}

fn take_search_word(tokens: &[SearchToken], pos: &mut usize) -> String {
    match tokens.get(*pos) {
        Some(SearchToken::Word(s)) => {
            *pos += 1;
            s.clone()
        }
        _ => String::new(),
    }
}

fn parse_search_key(tokens: &[SearchToken], pos: &mut usize) -> SearchExpr {
    let Some(tok) = tokens.get(*pos) else {
        return SearchExpr::All;
    };
    match tok {
        SearchToken::LParen => {
            *pos += 1;
            let inner = parse_search_and(tokens, pos);
            if matches!(tokens.get(*pos), Some(SearchToken::RParen)) {
                *pos += 1;
            }
            inner
        }
        SearchToken::RParen => {
            *pos += 1;
            SearchExpr::All
        }
        SearchToken::Word(raw) => {
            let word = raw.clone();
            *pos += 1;
            let upper = word.to_ascii_uppercase();
            match upper.as_str() {
                "CHARSET" => {
                    let _ = take_search_word(tokens, pos);
                    SearchExpr::All
                }
                "ALL" => SearchExpr::All,
                "SEEN" => SearchExpr::HasFlag("\\Seen".to_string()),
                "UNSEEN" => SearchExpr::NotFlag("\\Seen".to_string()),
                "FLAGGED" => SearchExpr::HasFlag("\\Flagged".to_string()),
                "UNFLAGGED" => SearchExpr::NotFlag("\\Flagged".to_string()),
                "ANSWERED" => SearchExpr::HasFlag("\\Answered".to_string()),
                "UNANSWERED" => SearchExpr::NotFlag("\\Answered".to_string()),
                "DRAFT" => SearchExpr::HasFlag("\\Draft".to_string()),
                "UNDRAFT" => SearchExpr::NotFlag("\\Draft".to_string()),
                "DELETED" => SearchExpr::HasFlag("\\Deleted".to_string()),
                "UNDELETED" => SearchExpr::NotFlag("\\Deleted".to_string()),
                "KEYWORD" => SearchExpr::HasFlag(take_search_word(tokens, pos)),
                "UNKEYWORD" => SearchExpr::NotFlag(take_search_word(tokens, pos)),
                "NOT" => SearchExpr::Not(Box::new(parse_search_key(tokens, pos))),
                "OR" => {
                    let lhs = parse_search_key(tokens, pos);
                    let rhs = parse_search_key(tokens, pos);
                    SearchExpr::Or(Box::new(lhs), Box::new(rhs))
                }
                "UID" => SearchExpr::Uid(take_search_word(tokens, pos)),
                "HEADER" => {
                    let field = take_search_word(tokens, pos);
                    let value = take_search_word(tokens, pos);
                    SearchExpr::Header(field, value)
                }
                "FROM" => SearchExpr::Header("from".to_string(), take_search_word(tokens, pos)),
                "TO" => SearchExpr::Header("to".to_string(), take_search_word(tokens, pos)),
                "CC" => SearchExpr::Header("cc".to_string(), take_search_word(tokens, pos)),
                "BCC" => SearchExpr::Header("bcc".to_string(), take_search_word(tokens, pos)),
                "SUBJECT" => {
                    SearchExpr::Header("subject".to_string(), take_search_word(tokens, pos))
                }
                "TEXT" => SearchExpr::Text(take_search_word(tokens, pos)),
                "BODY" => SearchExpr::Body(take_search_word(tokens, pos)),
                "LARGER" => {
                    let n = take_search_word(tokens, pos).parse::<usize>().unwrap_or(0);
                    SearchExpr::Larger(n)
                }
                "SMALLER" => {
                    let n = take_search_word(tokens, pos)
                        .parse::<usize>()
                        .unwrap_or(usize::MAX);
                    SearchExpr::Smaller(n)
                }
                "SINCE" => parse_imap_date(&take_search_word(tokens, pos))
                    .map(SearchExpr::Since)
                    .unwrap_or(SearchExpr::All),
                "BEFORE" => parse_imap_date(&take_search_word(tokens, pos))
                    .map(SearchExpr::Before)
                    .unwrap_or(SearchExpr::All),
                "ON" => parse_imap_date(&take_search_word(tokens, pos))
                    .map(SearchExpr::On)
                    .unwrap_or(SearchExpr::All),
                "SENTSINCE" => parse_imap_date(&take_search_word(tokens, pos))
                    .map(SearchExpr::SentSince)
                    .unwrap_or(SearchExpr::All),
                "SENTBEFORE" => parse_imap_date(&take_search_word(tokens, pos))
                    .map(SearchExpr::SentBefore)
                    .unwrap_or(SearchExpr::All),
                "SENTON" => parse_imap_date(&take_search_word(tokens, pos))
                    .map(SearchExpr::SentOn)
                    .unwrap_or(SearchExpr::All),
                other
                    if !other.is_empty()
                        && other
                            .chars()
                            .all(|c| c.is_ascii_digit() || c == ':' || c == '*' || c == ',') =>
                {
                    SearchExpr::Seq(word)
                }
                _ => SearchExpr::All,
            }
        }
    }
}

fn eval_search_expr(
    expr: &SearchExpr,
    msg: &StoredMessage,
    seq: u32,
    folder: &MailboxFolder,
) -> bool {
    match expr {
        SearchExpr::All => true,
        SearchExpr::And(list) => list.iter().all(|e| eval_search_expr(e, msg, seq, folder)),
        SearchExpr::Or(a, b) => {
            eval_search_expr(a, msg, seq, folder) || eval_search_expr(b, msg, seq, folder)
        }
        SearchExpr::Not(inner) => !eval_search_expr(inner, msg, seq, folder),
        SearchExpr::HasFlag(fl) => msg.flags.iter().any(|f| f.eq_ignore_ascii_case(fl)),
        SearchExpr::NotFlag(fl) => !msg.flags.iter().any(|f| f.eq_ignore_ascii_case(fl)),
        SearchExpr::Uid(range_str) => {
            let max_uid = folder.messages.iter().map(|m| m.uid).max().unwrap_or(0);
            let ranges = parse_sequence_ranges(range_str, max_uid);
            ranges
                .iter()
                .any(|&(lo, hi)| msg.uid >= lo && msg.uid <= hi)
        }
        SearchExpr::Seq(range_str) => {
            let ranges = parse_sequence_ranges(range_str, folder.messages.len() as u32);
            ranges.iter().any(|&(lo, hi)| seq >= lo && seq <= hi)
        }
        SearchExpr::Header(field, needle) => {
            let needle_lower = needle.to_lowercase();
            let values = extract_all_headers(&msg.raw, field);
            if needle_lower.is_empty() {
                return !values.is_empty();
            }
            values.iter().any(|val| {
                val.to_lowercase().contains(&needle_lower)
                    || decode_rfc2047(val).to_lowercase().contains(&needle_lower)
            })
        }
        SearchExpr::Text(needle) => {
            let needle_lower = needle.to_lowercase();
            let raw_hay = String::from_utf8_lossy(&msg.raw).to_lowercase();
            if raw_hay.contains(&needle_lower) {
                return true;
            }
            let headers_hay =
                decode_rfc2047(&String::from_utf8_lossy(&extract_raw_headers(&msg.raw)))
                    .to_lowercase();
            if headers_hay.contains(&needle_lower) {
                return true;
            }
            let decoded_body = decoded_searchable_body(&msg.raw).to_lowercase();
            decoded_body.contains(&needle_lower)
        }
        SearchExpr::Body(needle) => {
            let needle_lower = needle.to_lowercase();
            let raw_body = String::from_utf8_lossy(&extract_raw_body(&msg.raw)).to_lowercase();
            if raw_body.contains(&needle_lower) {
                return true;
            }
            let decoded_body = decoded_searchable_body(&msg.raw).to_lowercase();
            decoded_body.contains(&needle_lower)
        }
        SearchExpr::Larger(n) => msg.raw.len() > *n,
        SearchExpr::Smaller(n) => msg.raw.len() < *n,
        SearchExpr::Since(target) => message_internal_date(msg).is_some_and(|d| d >= *target),
        SearchExpr::Before(target) => message_internal_date(msg).is_some_and(|d| d < *target),
        SearchExpr::On(target) => message_internal_date(msg).is_some_and(|d| d == *target),
        SearchExpr::SentSince(target) => message_sent_date(msg).is_some_and(|d| d >= *target),
        SearchExpr::SentBefore(target) => message_sent_date(msg).is_some_and(|d| d < *target),
        SearchExpr::SentOn(target) => message_sent_date(msg).is_some_and(|d| d == *target),
    }
}

fn parse_imap_date(raw: &str) -> Option<NaiveDate> {
    let trimmed = raw.trim().trim_matches('"');
    let mut parts = trimmed.split('-');
    if let (Some(day), Some(mon), Some(year)) = (parts.next(), parts.next(), parts.next()) {
        if parts.next().is_none() && mon.len() == 3 {
            let mut chars = mon.chars();
            if let Some(first) = chars.next() {
                let normalized_mon = format!(
                    "{}{}",
                    first.to_ascii_uppercase(),
                    chars.as_str().to_ascii_lowercase()
                );
                let normalized = format!("{}-{}-{}", day.trim(), normalized_mon, year.trim());
                if let Ok(d) = NaiveDate::parse_from_str(&normalized, "%d-%b-%Y") {
                    return Some(d);
                }
            }
        }
    }
    if let Ok(d) = NaiveDate::parse_from_str(trimmed, "%d-%b-%Y") {
        return Some(d);
    }
    if let Ok(d) = NaiveDate::parse_from_str(trimmed, "%Y-%m-%d") {
        return Some(d);
    }
    None
}

fn message_internal_date(msg: &StoredMessage) -> Option<NaiveDate> {
    let trimmed = msg.internal_date.trim();
    if let Some(date_token) = trimmed.split_whitespace().next() {
        if let Some(d) = parse_imap_date(date_token) {
            return Some(d);
        }
    }
    if let Ok(dt) = DateTime::parse_from_rfc2822(trimmed) {
        return Some(dt.date_naive());
    }
    if let Ok(dt) = DateTime::parse_from_rfc3339(trimmed) {
        return Some(dt.date_naive());
    }
    None
}

fn message_sent_date(msg: &StoredMessage) -> Option<NaiveDate> {
    if let Some(date_hdr) = extract_header(&msg.raw, "date") {
        if let Ok(dt) = DateTime::parse_from_rfc2822(date_hdr.trim()) {
            return Some(dt.date_naive());
        }
    }
    message_internal_date(msg)
}

#[derive(Debug, Clone)]
struct MimePart {
    raw: Vec<u8>,
    body: Vec<u8>,
    media_type: String,
    media_subtype: String,
    params: Vec<(String, String)>,
    encoding: String,
    content_id: Option<String>,
    content_description: Option<String>,
    disposition: Option<(String, Vec<(String, String)>)>,
    children: Vec<MimePart>,
    embedded: Option<Box<MimePart>>,
}

fn parse_mime_part(raw: &[u8], depth: usize) -> MimePart {
    let body = extract_raw_body(raw);
    let ct_hdr = extract_header(raw, "content-type");
    let (media_type, media_subtype, params) = match ct_hdr {
        Some(ref val) => parse_content_type(val),
        None => (
            "TEXT".to_string(),
            "PLAIN".to_string(),
            vec![("CHARSET".to_string(), "UTF-8".to_string())],
        ),
    };
    let encoding = extract_header(raw, "content-transfer-encoding")
        .map(|s| s.trim().to_ascii_uppercase())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "7BIT".to_string());
    let content_id = extract_header(raw, "content-id").filter(|s| !s.is_empty());
    let content_description = extract_header(raw, "content-description").filter(|s| !s.is_empty());
    let disposition =
        extract_header(raw, "content-disposition").and_then(|v| parse_disposition(&v));

    let mut children = Vec::new();
    let mut embedded = None;

    if depth < 16 {
        if media_type.eq_ignore_ascii_case("MULTIPART") {
            if let Some((_, boundary)) = params
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case("boundary"))
            {
                if !boundary.is_empty() {
                    for chunk in split_multipart_body(&body, boundary) {
                        children.push(parse_mime_part(&chunk, depth + 1));
                    }
                }
            }
        } else if media_type.eq_ignore_ascii_case("MESSAGE")
            && media_subtype.eq_ignore_ascii_case("RFC822")
        {
            embedded = Some(Box::new(parse_mime_part(&body, depth + 1)));
        }
    }

    MimePart {
        raw: raw.to_vec(),
        body,
        media_type,
        media_subtype,
        params,
        encoding,
        content_id,
        content_description,
        disposition,
        children,
        embedded,
    }
}

fn parse_content_type(header_val: &str) -> (String, String, Vec<(String, String)>) {
    let segments = split_mime_header_params(header_val);
    let first = segments.first().map(String::as_str).unwrap_or("text/plain");
    let (ty, sub) = if let Some((a, b)) = first.split_once('/') {
        (a.trim().to_ascii_uppercase(), b.trim().to_ascii_uppercase())
    } else {
        ("TEXT".to_string(), "PLAIN".to_string())
    };
    let params = parse_kv_params(&segments[1..]);
    (ty, sub, params)
}

fn parse_disposition(header_val: &str) -> Option<(String, Vec<(String, String)>)> {
    let segments = split_mime_header_params(header_val);
    let kind = segments.first()?.trim().to_ascii_uppercase();
    if kind.is_empty() {
        return None;
    }
    let params = parse_kv_params(&segments[1..]);
    Some((kind, params))
}

fn split_mime_header_params(input: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    let mut escaped = false;
    for ch in input.chars() {
        if escaped {
            cur.push(ch);
            escaped = false;
            continue;
        }
        if ch == '\\' && in_quotes {
            cur.push(ch);
            escaped = true;
            continue;
        }
        if ch == '"' {
            in_quotes = !in_quotes;
            cur.push(ch);
        } else if ch == ';' && !in_quotes {
            let trimmed = cur.trim().to_string();
            if !trimmed.is_empty() {
                out.push(trimmed);
            }
            cur.clear();
        } else {
            cur.push(ch);
        }
    }
    let trimmed = cur.trim().to_string();
    if !trimmed.is_empty() {
        out.push(trimmed);
    }
    out
}

fn parse_kv_params(segments: &[String]) -> Vec<(String, String)> {
    let mut params = Vec::new();
    for seg in segments {
        if let Some((k, v)) = seg.split_once('=') {
            let key = k.trim().to_ascii_uppercase();
            let val = unquote_mime_value(v.trim());
            if !key.is_empty() {
                params.push((key, val));
            }
        }
    }
    params
}

fn unquote_mime_value(raw: &str) -> String {
    if raw.len() >= 2 && raw.starts_with('"') && raw.ends_with('"') {
        let inner = &raw[1..raw.len() - 1];
        let mut out = String::with_capacity(inner.len());
        let mut escaped = false;
        for ch in inner.chars() {
            if escaped {
                out.push(ch);
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else {
                out.push(ch);
            }
        }
        out
    } else {
        raw.to_string()
    }
}

fn split_multipart_body(body: &[u8], boundary: &str) -> Vec<Vec<u8>> {
    let dash_boundary = format!("--{boundary}").into_bytes();
    let end_boundary = format!("--{boundary}--").into_bytes();
    let mut parts = Vec::new();
    let mut cur_start: Option<usize> = None;
    let mut pos = 0usize;

    while pos <= body.len() {
        let line_end = body[pos..]
            .iter()
            .position(|&b| b == b'\n')
            .map(|rel| pos + rel)
            .unwrap_or(body.len());
        let raw_line = &body[pos..line_end];
        let trimmed_line = raw_line.strip_suffix(b"\r").unwrap_or(raw_line);
        let trimmed_ws = trim_trailing_ascii_ws(trimmed_line);

        let is_end = trimmed_ws == end_boundary.as_slice();
        let is_delim = is_end || trimmed_ws == dash_boundary.as_slice();

        if is_delim {
            if let Some(start) = cur_start {
                let mut part_end = pos;
                if part_end >= start + 2 && &body[part_end - 2..part_end] == b"\r\n" {
                    part_end -= 2;
                } else if part_end > start && body[part_end - 1] == b'\n' {
                    part_end -= 1;
                }
                if part_end >= start {
                    parts.push(body[start..part_end].to_vec());
                }
            }
            if is_end {
                break;
            }
            cur_start = if line_end < body.len() {
                Some(line_end + 1)
            } else {
                None
            };
        }

        if line_end == body.len() {
            break;
        }
        pos = line_end + 1;
    }

    parts
}

fn trim_trailing_ascii_ws(mut s: &[u8]) -> &[u8] {
    while let Some(&last) = s.last() {
        if last == b' ' || last == b'\t' {
            s = &s[..s.len() - 1];
        } else {
            break;
        }
    }
    s
}

fn format_bodystructure(part: &MimePart, extended: bool) -> String {
    if part.media_type.eq_ignore_ascii_case("MULTIPART") && !part.children.is_empty() {
        let mut children_str = String::new();
        for child in &part.children {
            children_str.push_str(&format_bodystructure(child, extended));
        }
        let subtype = quote_imap(&part.media_subtype);
        if extended {
            format!(
                "({children_str} {subtype} {} {} NIL NIL)",
                format_imap_params(&part.params),
                format_imap_disposition(&part.disposition)
            )
        } else {
            format!("({children_str} {subtype})")
        }
    } else if part.media_type.eq_ignore_ascii_case("MESSAGE")
        && part.media_subtype.eq_ignore_ascii_case("RFC822")
    {
        let env = format_envelope_raw(&part.body);
        let embedded_bs = match part.embedded {
            Some(ref inner) => format_bodystructure(inner, extended),
            None => "(\"TEXT\" \"PLAIN\" (\"CHARSET\" \"UTF-8\") NIL NIL \"7BIT\" 0 0)".to_string(),
        };
        let lines = part.body.iter().filter(|&&b| b == b'\n').count();
        let params = format_imap_params(&part.params);
        let cid = opt_imap_str(part.content_id.as_deref());
        let desc = opt_imap_str(part.content_description.as_deref());
        let enc = quote_imap(&part.encoding);
        if extended {
            format!(
                "(\"MESSAGE\" \"RFC822\" {params} {cid} {desc} {enc} {} {env} {embedded_bs} {lines} NIL {} NIL NIL)",
                part.body.len(),
                format_imap_disposition(&part.disposition)
            )
        } else {
            format!(
                "(\"MESSAGE\" \"RFC822\" {params} {cid} {desc} {enc} {} {env} {embedded_bs} {lines})",
                part.body.len()
            )
        }
    } else if part.media_type.eq_ignore_ascii_case("TEXT") {
        let mut effective_params = part.params.clone();
        if !effective_params
            .iter()
            .any(|(k, _)| k.eq_ignore_ascii_case("CHARSET"))
        {
            effective_params.push(("CHARSET".to_string(), "UTF-8".to_string()));
        }
        let params = format_imap_params(&effective_params);
        let cid = opt_imap_str(part.content_id.as_deref());
        let desc = opt_imap_str(part.content_description.as_deref());
        let enc = quote_imap(&part.encoding);
        let lines = part.body.iter().filter(|&&b| b == b'\n').count();
        let subtype = quote_imap(&part.media_subtype);
        if extended {
            format!(
                "(\"TEXT\" {subtype} {params} {cid} {desc} {enc} {} {lines} NIL {} NIL NIL)",
                part.body.len(),
                format_imap_disposition(&part.disposition)
            )
        } else {
            format!(
                "(\"TEXT\" {subtype} {params} {cid} {desc} {enc} {} {lines})",
                part.body.len()
            )
        }
    } else {
        let mtype = quote_imap(&part.media_type);
        let subtype = quote_imap(&part.media_subtype);
        let params = format_imap_params(&part.params);
        let cid = opt_imap_str(part.content_id.as_deref());
        let desc = opt_imap_str(part.content_description.as_deref());
        let enc = quote_imap(&part.encoding);
        if extended {
            format!(
                "({mtype} {subtype} {params} {cid} {desc} {enc} {} NIL {} NIL NIL)",
                part.body.len(),
                format_imap_disposition(&part.disposition)
            )
        } else {
            format!(
                "({mtype} {subtype} {params} {cid} {desc} {enc} {})",
                part.body.len()
            )
        }
    }
}

fn format_imap_params(params: &[(String, String)]) -> String {
    if params.is_empty() {
        return "NIL".to_string();
    }
    let items: Vec<String> = params
        .iter()
        .map(|(k, v)| format!("{} {}", quote_imap(&k.to_ascii_uppercase()), quote_imap(v)))
        .collect();
    format!("({})", items.join(" "))
}

fn format_imap_disposition(disp: &Option<(String, Vec<(String, String)>)>) -> String {
    match disp {
        Some((kind, params)) => format!(
            "({} {})",
            quote_imap(&kind.to_ascii_uppercase()),
            format_imap_params(params)
        ),
        None => "NIL".to_string(),
    }
}

fn format_envelope_raw(raw: &[u8]) -> String {
    let date = opt_imap_str(extract_header(raw, "date").as_deref());
    let subject = opt_imap_str(extract_header(raw, "subject").as_deref());
    let from = format_addr_list(extract_header(raw, "from").as_deref());
    let to = format_addr_list(extract_header(raw, "to").as_deref());
    let cc = format_addr_list(extract_header(raw, "cc").as_deref());
    let in_reply_to = opt_imap_str(extract_header(raw, "in-reply-to").as_deref());
    let message_id = opt_imap_str(extract_header(raw, "message-id").as_deref());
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
            if gt > lt {
                let n = entry[..lt].trim().trim_matches('"');
                let a = entry[lt + 1..gt].trim();
                (if n.is_empty() { None } else { Some(n) }, a)
            } else {
                (None, entry)
            }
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

fn filter_raw_headers(raw: &[u8], wanted: &[String], invert: bool) -> Vec<u8> {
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
        let matched = line
            .split_once(':')
            .is_some_and(|(name, _)| wanted.iter().any(|w| w.eq_ignore_ascii_case(name.trim())));
        keep_current = if invert { !matched } else { matched };
        if keep_current {
            out.push_str(line);
            out.push_str("\r\n");
        }
    }
    out.push_str("\r\n");
    out.into_bytes()
}

fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() {
        return Some(0);
    }
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn matches_imap_pattern(folder: &str, pattern: &str, delimiter: &str) -> bool {
    if pattern == "*" || pattern.is_empty() {
        return true;
    }
    let delim_char = delimiter.chars().next();
    let f_chars: Vec<char> = folder.chars().collect();
    let p_chars: Vec<char> = pattern.chars().collect();
    let m = f_chars.len();
    let n = p_chars.len();
    let mut dp = vec![vec![false; n + 1]; m + 1];
    dp[0][0] = true;
    for j in 1..=n {
        if p_chars[j - 1] == '*' || p_chars[j - 1] == '%' {
            dp[0][j] = dp[0][j - 1];
        }
    }
    for i in 1..=m {
        for j in 1..=n {
            let pc = p_chars[j - 1];
            let fc = f_chars[i - 1];
            if pc == '*' {
                dp[i][j] = dp[i][j - 1] || dp[i - 1][j];
            } else if pc == '%' {
                let not_delim = delim_char != Some(fc);
                dp[i][j] = dp[i][j - 1] || (not_delim && dp[i - 1][j]);
            } else if pc.eq_ignore_ascii_case(&fc) {
                dp[i][j] = dp[i - 1][j - 1];
            }
        }
    }
    dp[m][n]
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

fn extract_optional_paren_flags(input: &str) -> Option<Vec<String>> {
    let trimmed = input.trim_start();
    if !trimmed.starts_with('(') {
        return None;
    }
    let close = trimmed.find(')')?;
    let inner = &trimmed[1..close];
    Some(inner.split_whitespace().map(ToString::to_string).collect())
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
    let root = parse_mime_part(raw, 0);
    let mut out = String::new();
    collect_decoded_mime_text(&root, &mut out);
    out
}

fn collect_decoded_mime_text(part: &MimePart, out: &mut String) {
    if !part.children.is_empty() {
        for child in &part.children {
            collect_decoded_mime_text(child, out);
        }
        return;
    }
    if let Some(ref embedded) = part.embedded {
        out.push_str(&String::from_utf8_lossy(&extract_raw_headers(&part.body)));
        out.push('\n');
        collect_decoded_mime_text(embedded, out);
        return;
    }
    let cte = part.encoding.to_ascii_lowercase();
    let decoded = if cte.contains("base64") {
        decode_base64_loose(&part.body)
    } else if cte.contains("quoted-printable") {
        decode_quoted_printable(&part.body)
    } else {
        part.body.clone()
    };
    out.push_str(&String::from_utf8_lossy(&decoded));
    out.push('\n');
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

fn decode_quoted_printable(input: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(input.len());
    let mut i = 0;
    while i < input.len() {
        if input[i] == b'=' {
            if i + 2 < input.len() && input[i + 1] == b'\r' && input[i + 2] == b'\n' {
                i += 3;
                continue;
            }
            if i + 1 < input.len() && input[i + 1] == b'\n' {
                i += 2;
                continue;
            }
            if i + 2 < input.len() {
                if let (Some(hi), Some(lo)) = (hex_val(input[i + 1]), hex_val(input[i + 2])) {
                    out.push((hi << 4) | lo);
                    i += 3;
                    continue;
                }
            }
        }
        out.push(input[i]);
        i += 1;
    }
    out
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn decode_rfc2047(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(start) = rest.find("=?") {
        out.push_str(&rest[..start]);
        let after_start = &rest[start + 2..];
        let Some(q1) = after_start.find('?') else {
            out.push_str(&rest[start..]);
            return out;
        };
        let after_charset = &after_start[q1 + 1..];
        let Some(q2) = after_charset.find('?') else {
            out.push_str(&rest[start..]);
            return out;
        };
        let encoding = &after_charset[..q2];
        let after_enc = &after_charset[q2 + 1..];
        let Some(end) = after_enc.find("?=") else {
            out.push_str(&rest[start..]);
            return out;
        };
        let payload = &after_enc[..end];
        if encoding.eq_ignore_ascii_case("B") {
            let bytes = decode_base64_loose(payload.as_bytes());
            out.push_str(&String::from_utf8_lossy(&bytes));
        } else if encoding.eq_ignore_ascii_case("Q") {
            let replaced = payload.replace('_', " ");
            let bytes = decode_quoted_printable(replaced.as_bytes());
            out.push_str(&String::from_utf8_lossy(&bytes));
        } else {
            out.push_str(&rest[start..start + 2 + q1 + 1 + q2 + 1 + end + 2]);
        }
        rest = &after_enc[end + 2..];
    }
    out.push_str(rest);
    out
}
