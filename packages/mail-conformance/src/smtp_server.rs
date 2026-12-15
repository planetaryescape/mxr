//! Hardened loopback RFC 5321 / 6409 / 3207 / 6531 SMTP capture server with TLS & fault injection.

use crate::tls::LoopbackTls;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;

/// Configurable SMTP server capabilities and fault injection profile.
#[derive(Debug, Clone)]
pub struct SmtpProfile {
    pub require_auth: bool,
    pub expected_username: String,
    pub expected_password: String,
    pub enable_starttls: bool,
    pub implicit_tls: bool,
    pub striptls_downgrade: bool,
    pub pre_tls_injection: bool,
    pub enable_smtputf8: bool,
    pub max_size: Option<usize>,
    pub reject_rcpt_patterns: Vec<String>,
}

impl Default for SmtpProfile {
    fn default() -> Self {
        Self {
            require_auth: false,
            expected_username: "user@conformance.test".to_string(),
            expected_password: "conformance-password".to_string(),
            enable_starttls: false,
            implicit_tls: false,
            striptls_downgrade: false,
            pre_tls_injection: false,
            enable_smtputf8: true,
            max_size: Some(25 * 1024 * 1024),
            reject_rcpt_patterns: Vec::new(),
        }
    }
}

/// Fault switches for one SMTP server instance.
#[derive(Debug, Default)]
pub struct SmtpFaults {
    defer_4xx_once: AtomicBool,
    reject_5xx_once: AtomicBool,
}

impl SmtpFaults {
    pub fn arm_4xx_defer_once(&self) {
        self.defer_4xx_once.store(true, Ordering::SeqCst);
    }

    pub fn arm_5xx_reject_once(&self) {
        self.reject_5xx_once.store(true, Ordering::SeqCst);
    }

    fn take_4xx(&self) -> bool {
        self.defer_4xx_once.swap(false, Ordering::SeqCst)
    }

    fn take_5xx(&self) -> bool {
        self.reject_5xx_once.swap(false, Ordering::SeqCst)
    }
}

/// One complete SMTP transaction captured on the wire.
#[derive(Debug, Clone)]
pub struct CapturedTransmission {
    pub mail_from: String,
    pub mail_params: String,
    pub rcpt_to: Vec<String>,
    pub raw_data: Vec<u8>,
    pub had_bare_lf: bool,
    pub had_bare_cr: bool,
    pub max_wire_line_len: usize,
    pub used_tls: bool,
    pub post_tls_ehlo: bool,
    pub authenticated: bool,
}

impl CapturedTransmission {
    pub fn raw_text(&self) -> String {
        String::from_utf8_lossy(&self.raw_data).into_owned()
    }

    pub fn header_block(&self) -> String {
        let text = self.raw_text();
        text.split("\r\n\r\n")
            .next()
            .or_else(|| text.split("\n\n").next())
            .unwrap_or(&text)
            .to_string()
    }
}

/// Handle to a running loopback SMTP capture server.
pub struct SmtpServerHandle {
    pub port: u16,
    pub tls: Option<LoopbackTls>,
    transmissions: Arc<Mutex<Vec<CapturedTransmission>>>,
    command_log: Arc<Mutex<Vec<String>>>,
    faults: Arc<SmtpFaults>,
    task: JoinHandle<()>,
}

impl SmtpServerHandle {
    pub async fn start() -> std::io::Result<Self> {
        Self::start_with_profile(SmtpProfile::default(), None).await
    }

    pub async fn start_with_profile(
        profile: SmtpProfile,
        tls: Option<LoopbackTls>,
    ) -> std::io::Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let port = listener.local_addr()?.port();
        let transmissions = Arc::new(Mutex::new(Vec::new()));
        let command_log = Arc::new(Mutex::new(Vec::new()));
        let faults = Arc::new(SmtpFaults::default());
        let shared_tx = Arc::clone(&transmissions);
        let shared_log = Arc::clone(&command_log);
        let shared_faults = Arc::clone(&faults);
        let tls_clone = tls.clone();
        let task = tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let tx = Arc::clone(&shared_tx);
                let log = Arc::clone(&shared_log);
                let fl = Arc::clone(&shared_faults);
                let prof = profile.clone();
                let conn_tls = tls_clone.clone();
                tokio::spawn(async move {
                    let _ = handle_smtp_connection(stream, prof, conn_tls, tx, log, fl).await;
                });
            }
        });
        Ok(Self {
            port,
            tls,
            transmissions,
            command_log,
            faults,
            task,
        })
    }

    pub fn faults(&self) -> &SmtpFaults {
        &self.faults
    }

    pub fn transmissions(&self) -> Vec<CapturedTransmission> {
        self.transmissions
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    pub fn command_log(&self) -> Vec<String> {
        self.command_log
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    pub fn clear(&self) {
        if let Ok(mut g) = self.transmissions.lock() {
            g.clear();
        }
        if let Ok(mut g) = self.command_log.lock() {
            g.clear();
        }
    }
}

impl Drop for SmtpServerHandle {
    fn drop(&mut self) {
        self.task.abort();
    }
}

struct SmtpSessionState {
    profile: SmtpProfile,
    tls_active: bool,
    post_tls_ehlo: bool,
    greeted: bool,
    authenticated: bool,
    mail_from: Option<(String, String)>,
    rcpt_to: Vec<String>,
    transmissions: Arc<Mutex<Vec<CapturedTransmission>>>,
    command_log: Arc<Mutex<Vec<String>>>,
    faults: Arc<SmtpFaults>,
}

enum StepAction {
    Continue,
    UpgradeStartTls,
    Close,
}

async fn handle_smtp_connection(
    stream: TcpStream,
    profile: SmtpProfile,
    tls: Option<LoopbackTls>,
    transmissions: Arc<Mutex<Vec<CapturedTransmission>>>,
    command_log: Arc<Mutex<Vec<String>>>,
    faults: Arc<SmtpFaults>,
) -> std::io::Result<()> {
    if profile.implicit_tls {
        let Some(ref tls_ctx) = tls else {
            return Err(std::io::Error::other(
                "implicit_tls set without LoopbackTls",
            ));
        };
        let tls_stream = tls_ctx.acceptor.accept(stream).await?;
        let (r, w) = tokio::io::split(tls_stream);
        let mut reader = BufReader::new(r);
        let mut writer = w;
        let mut state = SmtpSessionState {
            profile,
            tls_active: true,
            post_tls_ehlo: false,
            greeted: false,
            authenticated: false,
            mail_from: None,
            rcpt_to: Vec::new(),
            transmissions,
            command_log,
            faults,
        };
        writer
            .write_all(b"220 mail-conformance.local ESMTP ready\r\n")
            .await?;
        writer.flush().await?;
        let _ = run_smtp_loop(&mut reader, &mut writer, &mut state).await?;
        return Ok(());
    }

    let mut reader = BufReader::new(stream);
    reader
        .get_mut()
        .write_all(b"220 mail-conformance.local ESMTP ready\r\n")
        .await?;
    reader.get_mut().flush().await?;

    let mut state = SmtpSessionState {
        profile: profile.clone(),
        tls_active: false,
        post_tls_ehlo: false,
        greeted: false,
        authenticated: false,
        mail_from: None,
        rcpt_to: Vec::new(),
        transmissions,
        command_log,
        faults,
    };

    let upgrade = {
        let mut line = String::new();
        let mut want_upgrade = false;
        loop {
            line.clear();
            let n = reader.read_line(&mut line).await?;
            if n == 0 {
                break;
            }
            match handle_smtp_line(&mut reader, &line, &mut state).await? {
                StepAction::Continue => {}
                StepAction::UpgradeStartTls => {
                    want_upgrade = true;
                    break;
                }
                StepAction::Close => break,
            }
        }
        want_upgrade
    };

    if upgrade {
        let Some(ref tls_ctx) = tls else {
            return Ok(());
        };
        let raw_stream = reader.into_inner();
        let tls_stream = tls_ctx.acceptor.accept(raw_stream).await?;
        let (r, mut w) = tokio::io::split(tls_stream);
        let mut tls_reader = BufReader::new(r);
        state.tls_active = true;
        state.post_tls_ehlo = false;
        state.greeted = false;
        state.authenticated = false;
        state.mail_from = None;
        state.rcpt_to.clear();
        let _ = run_smtp_loop(&mut tls_reader, &mut w, &mut state).await?;
    }

    Ok(())
}

async fn run_smtp_loop<R: AsyncBufRead + Unpin, W: AsyncWrite + Unpin>(
    reader: &mut R,
    writer: &mut W,
    state: &mut SmtpSessionState,
) -> std::io::Result<StepAction> {
    let mut line = String::new();
    loop {
        line.clear();
        let n = reader.read_line(&mut line).await?;
        if n == 0 {
            return Ok(StepAction::Close);
        }
        match handle_smtp_line_split(reader, writer, &line, state).await? {
            StepAction::Continue => {}
            other => return Ok(other),
        }
    }
}

async fn handle_smtp_line(
    reader: &mut BufReader<TcpStream>,
    line: &str,
    state: &mut SmtpSessionState,
) -> std::io::Result<StepAction> {
    let trimmed = line.trim_end_matches(['\r', '\n']);
    let upper = trimmed.to_ascii_uppercase();
    if let Ok(mut log) = state.command_log.lock() {
        log.push(trimmed.to_string());
    }

    if upper == "STARTTLS"
        && state.profile.enable_starttls
        && !state.profile.striptls_downgrade
        && !state.tls_active
    {
        if state.profile.pre_tls_injection {
            reader
                .get_mut()
                .write_all(b"220 2.0.0 Ready to start TLS\r\n250-INJECTED-PRE-TLS\r\n")
                .await?;
        } else {
            reader
                .get_mut()
                .write_all(b"220 2.0.0 Ready to start TLS\r\n")
                .await?;
        }
        reader.get_mut().flush().await?;
        return Ok(StepAction::UpgradeStartTls);
    }

    if upper == "DATA" {
        if state.mail_from.is_none() || state.rcpt_to.is_empty() {
            reader
                .get_mut()
                .write_all(b"503 5.5.1 Bad sequence of commands\r\n")
                .await?;
            reader.get_mut().flush().await?;
            return Ok(StepAction::Continue);
        }
        if state.faults.take_4xx() {
            reader
                .get_mut()
                .write_all(b"451 4.7.1 Temporary local problem, try again later\r\n")
                .await?;
            reader.get_mut().flush().await?;
            return Ok(StepAction::Continue);
        }
        if state.faults.take_5xx() {
            reader
                .get_mut()
                .write_all(b"550 5.7.1 Message permanently rejected\r\n")
                .await?;
            reader.get_mut().flush().await?;
            return Ok(StepAction::Continue);
        }
        reader
            .get_mut()
            .write_all(b"354 Start mail input; end with <CRLF>.<CRLF>\r\n")
            .await?;
        reader.get_mut().flush().await?;
        let captured = read_smtp_data(reader, state).await?;
        if let Ok(mut guard) = state.transmissions.lock() {
            guard.push(captured);
        }
        reader
            .get_mut()
            .write_all(b"250 2.0.0 OK queued\r\n")
            .await?;
        reader.get_mut().flush().await?;
        return Ok(StepAction::Continue);
    }

    if upper.starts_with("AUTH PLAIN") {
        let rest = trimmed.get(10..).unwrap_or("").trim().to_string();
        let b64 = if rest.is_empty() {
            reader.get_mut().write_all(b"334 \r\n").await?;
            reader.get_mut().flush().await?;
            let mut auth_line = String::new();
            let _ = reader.read_line(&mut auth_line).await?;
            auth_line.trim().to_string()
        } else {
            rest
        };
        let ok = verify_auth_plain(&b64, &state.profile);
        if ok {
            state.authenticated = true;
            reader
                .get_mut()
                .write_all(b"235 2.7.0 Authentication successful\r\n")
                .await?;
        } else {
            reader
                .get_mut()
                .write_all(b"535 5.7.8 Authentication credentials invalid\r\n")
                .await?;
        }
        reader.get_mut().flush().await?;
        return Ok(StepAction::Continue);
    }

    if upper.starts_with("AUTH LOGIN") {
        reader.get_mut().write_all(b"334 VXNlcm5hbWU6\r\n").await?;
        reader.get_mut().flush().await?;
        let mut user_b64 = String::new();
        let _ = reader.read_line(&mut user_b64).await?;
        reader.get_mut().write_all(b"334 UGFzc3dvcmQ6\r\n").await?;
        reader.get_mut().flush().await?;
        let mut pass_b64 = String::new();
        let _ = reader.read_line(&mut pass_b64).await?;
        let ok = verify_auth_login(user_b64.trim(), pass_b64.trim(), &state.profile);
        if ok {
            state.authenticated = true;
            reader
                .get_mut()
                .write_all(b"235 2.7.0 Authentication successful\r\n")
                .await?;
        } else {
            reader
                .get_mut()
                .write_all(b"535 5.7.8 Authentication credentials invalid\r\n")
                .await?;
        }
        reader.get_mut().flush().await?;
        return Ok(StepAction::Continue);
    }

    let (resp, action) = process_simple_smtp_cmd(trimmed, &upper, state);
    reader.get_mut().write_all(resp.as_bytes()).await?;
    reader.get_mut().flush().await?;
    Ok(action)
}

async fn handle_smtp_line_split<R: AsyncBufRead + Unpin, W: AsyncWrite + Unpin>(
    reader: &mut R,
    writer: &mut W,
    line: &str,
    state: &mut SmtpSessionState,
) -> std::io::Result<StepAction> {
    let trimmed = line.trim_end_matches(['\r', '\n']);
    let upper = trimmed.to_ascii_uppercase();
    if let Ok(mut log) = state.command_log.lock() {
        log.push(trimmed.to_string());
    }

    if upper == "DATA" {
        if state.mail_from.is_none() || state.rcpt_to.is_empty() {
            writer
                .write_all(b"503 5.5.1 Bad sequence of commands\r\n")
                .await?;
            writer.flush().await?;
            return Ok(StepAction::Continue);
        }
        if state.faults.take_4xx() {
            writer
                .write_all(b"451 4.7.1 Temporary local problem, try again later\r\n")
                .await?;
            writer.flush().await?;
            return Ok(StepAction::Continue);
        }
        if state.faults.take_5xx() {
            writer
                .write_all(b"550 5.7.1 Message permanently rejected\r\n")
                .await?;
            writer.flush().await?;
            return Ok(StepAction::Continue);
        }
        writer
            .write_all(b"354 Start mail input; end with <CRLF>.<CRLF>\r\n")
            .await?;
        writer.flush().await?;
        let captured = read_smtp_data(reader, state).await?;
        if let Ok(mut guard) = state.transmissions.lock() {
            guard.push(captured);
        }
        writer.write_all(b"250 2.0.0 OK queued\r\n").await?;
        writer.flush().await?;
        return Ok(StepAction::Continue);
    }

    if upper.starts_with("AUTH PLAIN") {
        let rest = trimmed.get(10..).unwrap_or("").trim().to_string();
        let b64 = if rest.is_empty() {
            writer.write_all(b"334 \r\n").await?;
            writer.flush().await?;
            let mut auth_line = String::new();
            let _ = reader.read_line(&mut auth_line).await?;
            auth_line.trim().to_string()
        } else {
            rest
        };
        if verify_auth_plain(&b64, &state.profile) {
            state.authenticated = true;
            writer
                .write_all(b"235 2.7.0 Authentication successful\r\n")
                .await?;
        } else {
            writer
                .write_all(b"535 5.7.8 Authentication credentials invalid\r\n")
                .await?;
        }
        writer.flush().await?;
        return Ok(StepAction::Continue);
    }

    if upper.starts_with("AUTH LOGIN") {
        writer.write_all(b"334 VXNlcm5hbWU6\r\n").await?;
        writer.flush().await?;
        let mut user_b64 = String::new();
        let _ = reader.read_line(&mut user_b64).await?;
        writer.write_all(b"334 UGFzc3dvcmQ6\r\n").await?;
        writer.flush().await?;
        let mut pass_b64 = String::new();
        let _ = reader.read_line(&mut pass_b64).await?;
        if verify_auth_login(user_b64.trim(), pass_b64.trim(), &state.profile) {
            state.authenticated = true;
            writer
                .write_all(b"235 2.7.0 Authentication successful\r\n")
                .await?;
        } else {
            writer
                .write_all(b"535 5.7.8 Authentication credentials invalid\r\n")
                .await?;
        }
        writer.flush().await?;
        return Ok(StepAction::Continue);
    }

    let (resp, action) = process_simple_smtp_cmd(trimmed, &upper, state);
    writer.write_all(resp.as_bytes()).await?;
    writer.flush().await?;
    Ok(action)
}

fn process_simple_smtp_cmd(
    trimmed: &str,
    upper: &str,
    state: &mut SmtpSessionState,
) -> (String, StepAction) {
    if upper.starts_with("EHLO") {
        state.greeted = true;
        if state.tls_active {
            state.post_tls_ehlo = true;
        }
        let mut caps = vec![
            "250-mail-conformance.local".to_string(),
            "250-PIPELINING".to_string(),
            "250-8BITMIME".to_string(),
            "250-ENHANCEDSTATUSCODES".to_string(),
        ];
        if state.profile.enable_smtputf8 {
            caps.push("250-SMTPUTF8".to_string());
        }
        if let Some(sz) = state.profile.max_size {
            caps.push(format!("250-SIZE {sz}"));
        }
        if state.profile.enable_starttls && !state.profile.striptls_downgrade && !state.tls_active {
            caps.push("250-STARTTLS".to_string());
        }
        caps.push("250 AUTH PLAIN LOGIN".to_string());
        return (format!("{}\r\n", caps.join("\r\n")), StepAction::Continue);
    }
    if upper.starts_with("HELO") {
        state.greeted = true;
        return (
            "250 mail-conformance.local\r\n".to_string(),
            StepAction::Continue,
        );
    }
    if upper.starts_with("MAIL FROM:") {
        if state.profile.require_auth && !state.authenticated {
            return (
                "530 5.7.0 Authentication required\r\n".to_string(),
                StepAction::Continue,
            );
        }
        let rest = trimmed.get(10..).unwrap_or("").trim();
        let addr = extract_smtp_addr(rest);
        let params = extract_smtp_params(rest);
        if !state.profile.enable_smtputf8
            && (!addr.is_ascii() || params.to_ascii_uppercase().contains("SMTPUTF8"))
        {
            return (
                "553 5.6.7 SMTPUTF8 not supported\r\n".to_string(),
                StepAction::Continue,
            );
        }
        state.mail_from = Some((addr, params));
        state.rcpt_to.clear();
        return ("250 2.1.0 OK\r\n".to_string(), StepAction::Continue);
    }
    if upper.starts_with("RCPT TO:") {
        if state.mail_from.is_none() {
            return (
                "503 5.5.1 Need MAIL before RCPT\r\n".to_string(),
                StepAction::Continue,
            );
        }
        let addr = extract_smtp_addr(trimmed.get(8..).unwrap_or(""));
        if !state.profile.enable_smtputf8 && !addr.is_ascii() {
            return (
                "553 5.6.7 SMTPUTF8 not supported\r\n".to_string(),
                StepAction::Continue,
            );
        }
        if state.profile.reject_rcpt_patterns.iter().any(|pat| {
            addr.to_ascii_lowercase()
                .contains(&pat.to_ascii_lowercase())
        }) {
            return (
                format!("550 5.1.1 <{addr}>: Recipient address rejected\r\n"),
                StepAction::Continue,
            );
        }
        state.rcpt_to.push(addr);
        return ("250 2.1.5 OK\r\n".to_string(), StepAction::Continue);
    }
    if upper == "RSET" {
        state.mail_from = None;
        state.rcpt_to.clear();
        return ("250 2.0.0 OK\r\n".to_string(), StepAction::Continue);
    }
    if upper == "NOOP" {
        return ("250 2.0.0 OK\r\n".to_string(), StepAction::Continue);
    }
    if upper == "QUIT" {
        return ("221 2.0.0 Bye\r\n".to_string(), StepAction::Close);
    }
    (
        "500 5.5.1 Command unrecognized\r\n".to_string(),
        StepAction::Continue,
    )
}

async fn read_smtp_data<R: AsyncBufRead + Unpin>(
    reader: &mut R,
    state: &mut SmtpSessionState,
) -> std::io::Result<CapturedTransmission> {
    let mut raw_data = Vec::new();
    let mut data_line = Vec::new();
    let mut had_bare_lf = false;
    let mut had_bare_cr = false;
    let mut max_wire_line_len = 0usize;

    loop {
        data_line.clear();
        let read = reader.read_until(b'\n', &mut data_line).await?;
        if read == 0 {
            break;
        }
        if data_line == b".\r\n" {
            break;
        }
        if data_line == b".\n" {
            had_bare_lf = true;
            break;
        }
        if !data_line.ends_with(b"\r\n") {
            had_bare_lf = true;
        }
        let body_slice = data_line
            .strip_suffix(b"\r\n")
            .or_else(|| data_line.strip_suffix(b"\n"))
            .unwrap_or(&data_line);
        if body_slice.contains(&b'\r') {
            had_bare_cr = true;
        }
        max_wire_line_len = max_wire_line_len.max(body_slice.len());
        if data_line.starts_with(b"..") {
            raw_data.extend_from_slice(&data_line[1..]);
        } else {
            raw_data.extend_from_slice(&data_line);
        }
    }

    let (mail_from, mail_params) = state.mail_from.take().unwrap_or_default();
    Ok(CapturedTransmission {
        mail_from,
        mail_params,
        rcpt_to: std::mem::take(&mut state.rcpt_to),
        raw_data,
        had_bare_lf,
        had_bare_cr,
        max_wire_line_len,
        used_tls: state.tls_active,
        post_tls_ehlo: state.post_tls_ehlo,
        authenticated: state.authenticated,
    })
}

fn verify_auth_plain(b64: &str, profile: &SmtpProfile) -> bool {
    if !profile.require_auth {
        return true;
    }
    use base64::Engine;
    let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(b64) else {
        return false;
    };
    let parts: Vec<&[u8]> = bytes.split(|&b| b == 0).collect();
    if parts.len() < 3 {
        return false;
    }
    let user = String::from_utf8_lossy(parts[1]);
    let pass = String::from_utf8_lossy(parts[2]);
    user == profile.expected_username && pass == profile.expected_password
}

fn verify_auth_login(user_b64: &str, pass_b64: &str, profile: &SmtpProfile) -> bool {
    if !profile.require_auth {
        return true;
    }
    use base64::Engine;
    let Ok(u) = base64::engine::general_purpose::STANDARD.decode(user_b64) else {
        return false;
    };
    let Ok(p) = base64::engine::general_purpose::STANDARD.decode(pass_b64) else {
        return false;
    };
    String::from_utf8_lossy(&u) == profile.expected_username
        && String::from_utf8_lossy(&p) == profile.expected_password
}

fn extract_smtp_addr(raw: &str) -> String {
    let s = raw.trim();
    if let (Some(open), Some(close)) = (s.find('<'), s.find('>')) {
        if close > open {
            return s[open + 1..close].trim().to_string();
        }
    }
    s.split_whitespace().next().unwrap_or("").to_string()
}

fn extract_smtp_params(raw: &str) -> String {
    let s = raw.trim();
    if let Some(close) = s.find('>') {
        return s[close + 1..].trim().to_string();
    }
    String::new()
}
