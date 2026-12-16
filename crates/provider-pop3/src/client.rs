//! Async RFC 1939 + RFC 2449 + RFC 2595 POP3 client and TLS transport.

use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::Duration;

use constant_time_eq::constant_time_eq_32;
use sha2::{Digest, Sha256};
use tokio::io::{
    AsyncBufRead, AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader,
    ReadBuf,
};
use tokio::net::TcpStream;

use crate::config::{is_loopback_host, is_loopback_ip, Pop3Config, Pop3TlsMode};
use crate::error::Pop3Error;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);
const COMMAND_TIMEOUT: Duration = Duration::from_secs(60);
const RETR_TIMEOUT: Duration = Duration::from_secs(180);

const MAX_STATUS_LINE_BYTES: usize = 8 * 1024;
const MAX_MULTILINE_LINE_BYTES: usize = 1024 * 1024;
const MAX_UIDL_RESPONSE_BYTES: usize = 16 * 1024 * 1024;
const MAX_MESSAGE_BYTES: usize = 64 * 1024 * 1024;
const MAX_PRE_TLS_DISCARD_BYTES: usize = 64 * 1024;

/// SHA-256 fingerprint of a server's DER-encoded leaf X.509 certificate.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct CertFingerprint([u8; 32]);

impl CertFingerprint {
    /// Compute the SHA-256 fingerprint of DER-encoded certificate bytes.
    pub fn of_der(der: &[u8]) -> Self {
        Self(Sha256::digest(der).into())
    }

    /// Parse 64 hexadecimal digits, ignoring colons and ASCII whitespace.
    pub fn parse(input: &str) -> Result<Self, Pop3Error> {
        let digits: Vec<u8> = input
            .bytes()
            .filter(|b| *b != b':' && !b.is_ascii_whitespace())
            .collect();
        let invalid = || {
            Pop3Error::Connection(
                "tls_cert_sha256 must be the SHA-256 of the server certificate as 64 hex digits"
                    .to_string(),
            )
        };
        if digits.len() != 64 {
            return Err(invalid());
        }
        let mut bytes = [0u8; 32];
        let (pairs, _) = digits.as_chunks::<2>();
        for (slot, pair) in bytes.iter_mut().zip(pairs) {
            let hi = hex_value(pair[0]).ok_or_else(invalid)?;
            let lo = hex_value(pair[1]).ok_or_else(invalid)?;
            *slot = (hi << 4) | lo;
        }
        Ok(Self(bytes))
    }

    /// Compare two fingerprints in constant time.
    pub fn matches(&self, other: &Self) -> bool {
        constant_time_eq_32(&self.0, &other.0)
    }
}

const fn hex_value(digit: u8) -> Option<u8> {
    match digit {
        b'0'..=b'9' => Some(digit - b'0'),
        b'a'..=b'f' => Some(digit - b'a' + 10),
        b'A'..=b'F' => Some(digit - b'A' + 10),
        _ => None,
    }
}

impl fmt::Display for CertFingerprint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for byte in self.0 {
            write!(f, "{byte:02x}")?;
        }
        Ok(())
    }
}

impl fmt::Debug for CertFingerprint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "CertFingerprint({self})")
    }
}

#[derive(Debug, Clone, Copy)]
enum Verify {
    System,
    Pinned(CertFingerprint),
    InspectOnly,
}

enum Pop3Stream {
    Plain(TcpStream),
    Tls(async_native_tls::TlsStream<TcpStream>),
}

impl fmt::Debug for Pop3Stream {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Plain(_) => f.write_str("Pop3Stream::Plain"),
            Self::Tls(_) => f.write_str("Pop3Stream::Tls"),
        }
    }
}

impl AsyncRead for Pop3Stream {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        match self.get_mut() {
            Self::Plain(stream) => Pin::new(stream).poll_read(cx, buf),
            Self::Tls(stream) => Pin::new(stream).poll_read(cx, buf),
        }
    }
}

impl AsyncWrite for Pop3Stream {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        match self.get_mut() {
            Self::Plain(stream) => Pin::new(stream).poll_write(cx, buf),
            Self::Tls(stream) => Pin::new(stream).poll_write(cx, buf),
        }
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        match self.get_mut() {
            Self::Plain(stream) => Pin::new(stream).poll_flush(cx),
            Self::Tls(stream) => Pin::new(stream).poll_flush(cx),
        }
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        match self.get_mut() {
            Self::Plain(stream) => Pin::new(stream).poll_shutdown(cx),
            Self::Tls(stream) => Pin::new(stream).poll_shutdown(cx),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum StatusLine {
    Ok(String),
    Err(String),
}

/// Async RFC 1939 POP3 client over implicit TLS, mandatory `STLS`, or loopback plaintext.
pub struct Pop3Client {
    stream: BufReader<Pop3Stream>,
}

impl fmt::Debug for Pop3Client {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Pop3Client")
            .field("stream", self.stream.get_ref())
            .finish()
    }
}

impl Pop3Client {
    /// Open a POP3 connection secured per `config` and consume the initial `+OK` greeting.
    pub async fn connect(config: &Pop3Config) -> Result<Self, Pop3Error> {
        config.validate()?;
        let verify = match config.pinned_fingerprint()? {
            Some(pin) => Verify::Pinned(pin),
            None => Verify::System,
        };
        bounded(
            "connect",
            CONNECT_TIMEOUT,
            Self::connect_inner(config, verify),
        )
        .await
    }

    async fn connect_inner(config: &Pop3Config, verify: Verify) -> Result<Self, Pop3Error> {
        let tcp = TcpStream::connect((config.host.as_str(), config.port))
            .await
            .map_err(|err| {
                Pop3Error::Connection(format!(
                    "failed to connect to {}:{}: {err}",
                    config.host, config.port
                ))
            })?;

        match config.tls_mode {
            Pop3TlsMode::None => {
                let peer = tcp
                    .peer_addr()
                    .map_err(|err| Pop3Error::Connection(err.to_string()))?;
                if !is_loopback_ip(peer.ip()) {
                    return Err(Pop3Error::Connection(format!(
                        "refusing plaintext POP3: {} resolved to {}, which is not a loopback \
                         address. Use implicit TLS (port 995) or STLS (port 110).",
                        config.host,
                        peer.ip()
                    )));
                }
                let mut client = Self {
                    stream: BufReader::new(Pop3Stream::Plain(tcp)),
                };
                let _ = client.read_status_line().await?;
                Ok(client)
            }
            Pop3TlsMode::Implicit => {
                let tls = tls_handshake(&config.host, config.port, tcp, verify).await?;
                let mut client = Self {
                    stream: BufReader::new(Pop3Stream::Tls(tls)),
                };
                let _ = client.read_status_line().await?;
                Ok(client)
            }
            Pop3TlsMode::Starttls => {
                let tcp = negotiate_starttls(tcp, &config.host, config.port).await?;
                let tls = tls_handshake(&config.host, config.port, tcp, verify).await?;
                Ok(Self {
                    stream: BufReader::new(Pop3Stream::Tls(tls)),
                })
            }
        }
    }

    /// Read and validate a single POP3 status line, returning the detail after `+OK`
    /// or an error on `-ERR` or malformed output.
    pub async fn read_status_line(&mut self) -> Result<String, Pop3Error> {
        match self.read_raw_status_line().await? {
            StatusLine::Ok(detail) => Ok(detail),
            StatusLine::Err(detail) => Err(Pop3Error::Protocol(format!(
                "POP3 server returned -ERR: {detail}"
            ))),
        }
    }

    async fn read_raw_status_line(&mut self) -> Result<StatusLine, Pop3Error> {
        let raw = bounded(
            "read status line",
            COMMAND_TIMEOUT,
            read_bounded_line(&mut self.stream, MAX_STATUS_LINE_BYTES),
        )
        .await?;
        parse_status_line(&raw)
    }

    /// Read a POP3 multi-line response terminated by `.\r\n` with RFC 1939 §3 dot-unstuffing,
    /// preserving raw bytes for downstream charset-aware MIME parsing.
    pub async fn read_multiline(&mut self) -> Result<Vec<u8>, Pop3Error> {
        self.read_multiline_bounded(MAX_MESSAGE_BYTES, RETR_TIMEOUT)
            .await
    }

    async fn read_multiline_bounded(
        &mut self,
        max_total_bytes: usize,
        timeout: Duration,
    ) -> Result<Vec<u8>, Pop3Error> {
        bounded("read multiline response", timeout, async {
            let mut body = Vec::new();
            loop {
                let line = read_bounded_line(&mut self.stream, MAX_MULTILINE_LINE_BYTES).await?;
                let Some(unstuffed) = dot_unstuff_line(&line) else {
                    return Ok(body);
                };
                if body.len().saturating_add(unstuffed.len()) > max_total_bytes {
                    return Err(Pop3Error::Protocol(format!(
                        "POP3 multi-line response exceeded maximum size of {max_total_bytes} bytes"
                    )));
                }
                body.extend_from_slice(unstuffed);
            }
        })
        .await
    }

    async fn send_command(&mut self, command: &str) -> Result<(), Pop3Error> {
        if has_command_injection_char(command) {
            return Err(Pop3Error::Config(
                "POP3 command contains forbidden control characters".to_string(),
            ));
        }
        bounded("send command", COMMAND_TIMEOUT, async {
            self.stream.get_mut().write_all(command.as_bytes()).await?;
            self.stream.get_mut().write_all(b"\r\n").await?;
            self.stream.get_mut().flush().await?;
            Ok(())
        })
        .await
    }

    /// Authenticate via `USER` and `PASS` when `auth_required` is true or `username` is non-empty.
    pub async fn authenticate(
        &mut self,
        username: &str,
        password: &str,
        auth_required: bool,
    ) -> Result<(), Pop3Error> {
        if !auth_required && username.is_empty() {
            return Ok(());
        }
        if has_command_injection_char(username) || has_command_injection_char(password) {
            return Err(Pop3Error::Config(
                "POP3 credentials must not contain CR, LF, or NUL".to_string(),
            ));
        }

        self.send_command(&format!("USER {username}")).await?;
        match self.read_raw_status_line().await? {
            StatusLine::Ok(_) => {}
            StatusLine::Err(detail) => {
                return Err(Pop3Error::Auth(format!("USER rejected: {detail}")));
            }
        }

        self.send_command(&format!("PASS {password}")).await?;
        match self.read_raw_status_line().await? {
            StatusLine::Ok(_) => Ok(()),
            StatusLine::Err(detail) => Err(Pop3Error::Auth(format!("PASS rejected: {detail}"))),
        }
    }

    /// Send `STAT` and return `(message_count, total_octets)`.
    pub async fn stat(&mut self) -> Result<(u32, u64), Pop3Error> {
        self.send_command("STAT").await?;
        let detail = self.read_status_line().await?;
        let mut parts = detail.split_whitespace();
        let count_str = parts
            .next()
            .ok_or_else(|| Pop3Error::Protocol(format!("malformed STAT response: {detail}")))?;
        let octets_str = parts
            .next()
            .ok_or_else(|| Pop3Error::Protocol(format!("malformed STAT response: {detail}")))?;
        let count = count_str.parse::<u32>().map_err(|_| {
            Pop3Error::Protocol(format!("invalid message count in STAT response: {detail}"))
        })?;
        let octets = octets_str.parse::<u64>().map_err(|_| {
            Pop3Error::Protocol(format!("invalid octet count in STAT response: {detail}"))
        })?;
        Ok((count, octets))
    }

    /// Send `NOOP` and validate `+OK`.
    pub async fn noop(&mut self) -> Result<(), Pop3Error> {
        self.send_command("NOOP").await?;
        let _ = self.read_status_line().await?;
        Ok(())
    }

    /// Send `UIDL` (RFC 1939 §7) and return `(msg_num, uidl)` pairs.
    pub async fn uidl(&mut self) -> Result<Vec<(u32, String)>, Pop3Error> {
        self.send_command("UIDL").await?;
        match self.read_raw_status_line().await? {
            StatusLine::Ok(_) => {}
            StatusLine::Err(detail) => {
                return Err(Pop3Error::Protocol(format!(
                    "POP3 server rejected UIDL (RFC 1939 §7): {detail}"
                )));
            }
        }
        let raw = self
            .read_multiline_bounded(MAX_UIDL_RESPONSE_BYTES, COMMAND_TIMEOUT)
            .await?;
        parse_uidl_listing(&raw)
    }

    /// Send `RETR <msg_num>` and return raw, dot-unstuffed RFC 5322 message bytes.
    pub async fn retr(&mut self, msg_num: u32) -> Result<Vec<u8>, Pop3Error> {
        self.send_command(&format!("RETR {msg_num}")).await?;
        let _ = self.read_status_line().await?;
        self.read_multiline().await
    }

    /// Send `DELE <msg_num>` and validate `+OK`. Deletion commits only upon `QUIT`.
    pub async fn dele(&mut self, msg_num: u32) -> Result<(), Pop3Error> {
        self.send_command(&format!("DELE {msg_num}")).await?;
        let _ = self.read_status_line().await?;
        Ok(())
    }

    /// Send `QUIT` and validate `+OK`, committing any pending `DELE` commands.
    pub async fn quit(&mut self) -> Result<(), Pop3Error> {
        self.send_command("QUIT").await?;
        let _ = self.read_status_line().await?;
        Ok(())
    }
}

/// Connect, authenticate, issue `STAT`, and `QUIT` to verify server reachability and credentials.
pub async fn test_connection(config: &Pop3Config) -> Result<(), Pop3Error> {
    let mut client = Pop3Client::connect(config).await?;
    client
        .authenticate(&config.username, &config.password, config.auth_required)
        .await?;
    let _ = client.stat().await?;
    client.quit().await?;
    Ok(())
}

/// Connect without authenticating and return the lowercase hex SHA-256 of the server's
/// leaf certificate, or `None` when `tls_mode == Pop3TlsMode::None` on loopback.
pub async fn probe_server_certificate_sha256(
    config: &Pop3Config,
) -> Result<Option<String>, Pop3Error> {
    if config.host.trim().is_empty() {
        return Err(Pop3Error::Config("POP3 host must not be empty".to_string()));
    }
    if config.port == 0 {
        return Err(Pop3Error::Config("POP3 port must be non-zero".to_string()));
    }
    if config.tls_mode == Pop3TlsMode::None {
        if !is_loopback_host(&config.host) {
            return Err(Pop3Error::Connection(format!(
                "refusing plaintext POP3 probe for non-loopback host {}:{}",
                config.host, config.port
            )));
        }
        return Ok(None);
    }

    bounded("certificate probe", CONNECT_TIMEOUT, async {
        let tcp = TcpStream::connect((config.host.as_str(), config.port))
            .await
            .map_err(|err| {
                Pop3Error::Connection(format!(
                    "failed to connect to {}:{}: {err}",
                    config.host, config.port
                ))
            })?;
        let tcp = match config.tls_mode {
            Pop3TlsMode::Implicit => tcp,
            Pop3TlsMode::Starttls => negotiate_starttls(tcp, &config.host, config.port).await?,
            Pop3TlsMode::None => return Ok(None),
        };
        let tls = tls_handshake(&config.host, config.port, tcp, Verify::InspectOnly).await?;
        Ok(Some(peer_fingerprint(&tls)?.to_string()))
    })
    .await
}

/// Apply RFC 1939 §3 dot-unstuffing to one line of a multi-line response.
/// Returns `None` when `line` is the termination line (`.\r\n` or `.\n`).
pub fn dot_unstuff_line(line: &[u8]) -> Option<&[u8]> {
    if line == b".\r\n" || line == b".\n" {
        return None;
    }
    if line.starts_with(b"..") {
        Some(&line[1..])
    } else {
        Some(line)
    }
}

fn has_command_injection_char(value: &str) -> bool {
    value.bytes().any(|b| matches!(b, b'\r' | b'\n' | b'\0'))
}

async fn bounded<T>(
    operation: &str,
    limit: Duration,
    future: impl Future<Output = Result<T, Pop3Error>>,
) -> Result<T, Pop3Error> {
    tokio::time::timeout(limit, future).await.map_err(|_| {
        Pop3Error::Timeout(format!(
            "POP3 {operation} timed out after {}s",
            limit.as_secs()
        ))
    })?
}

async fn read_bounded_line<R: AsyncBufRead + Unpin>(
    reader: &mut R,
    max_bytes: usize,
) -> Result<Vec<u8>, Pop3Error> {
    let mut line = Vec::new();
    loop {
        let available = reader.fill_buf().await?;
        if available.is_empty() {
            return Err(Pop3Error::Connection(
                "POP3 server closed the connection unexpectedly".to_string(),
            ));
        }
        if let Some(newline_pos) = available.iter().position(|&b| b == b'\n') {
            let take = newline_pos + 1;
            if line.len().saturating_add(take) > max_bytes {
                return Err(Pop3Error::Protocol(format!(
                    "POP3 server line exceeded maximum length of {max_bytes} bytes"
                )));
            }
            line.extend_from_slice(&available[..take]);
            reader.consume(take);
            return Ok(line);
        }
        let take = available.len();
        if line.len().saturating_add(take) > max_bytes {
            return Err(Pop3Error::Protocol(format!(
                "POP3 server line exceeded maximum length of {max_bytes} bytes"
            )));
        }
        line.extend_from_slice(available);
        reader.consume(take);
    }
}

fn parse_status_line(raw: &[u8]) -> Result<StatusLine, Pop3Error> {
    let trimmed = strip_crlf(raw);
    let text = String::from_utf8_lossy(trimmed);
    if has_status_prefix(&text, "+OK") {
        let detail = text.get(3..).unwrap_or_default().trim().to_string();
        return Ok(StatusLine::Ok(detail));
    }
    if has_status_prefix(&text, "-ERR") {
        let detail = text.get(4..).unwrap_or_default().trim().to_string();
        return Ok(StatusLine::Err(detail));
    }
    Err(Pop3Error::Protocol(format!(
        "unexpected POP3 status line: {text}"
    )))
}

fn has_status_prefix(line: &str, indicator: &str) -> bool {
    let len = indicator.len();
    line.get(..len)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(indicator))
        && line.as_bytes().get(len).is_none_or(u8::is_ascii_whitespace)
}

fn strip_crlf(bytes: &[u8]) -> &[u8] {
    let without_lf = bytes.strip_suffix(b"\n").unwrap_or(bytes);
    without_lf.strip_suffix(b"\r").unwrap_or(without_lf)
}

fn parse_uidl_listing(raw: &[u8]) -> Result<Vec<(u32, String)>, Pop3Error> {
    let text = String::from_utf8_lossy(raw);
    let mut entries = Vec::new();
    for raw_line in text.split('\n') {
        let line = raw_line.trim_end_matches('\r').trim();
        if line.is_empty() {
            continue;
        }
        let (num_str, uidl_raw) = line
            .split_once(char::is_whitespace)
            .ok_or_else(|| Pop3Error::Protocol(format!("malformed UIDL entry: {line}")))?;
        let msg_num = num_str.parse::<u32>().map_err(|_| {
            Pop3Error::Protocol(format!("invalid message number in UIDL entry: {line}"))
        })?;
        if msg_num == 0 {
            return Err(Pop3Error::Protocol(format!(
                "POP3 UIDL message number must be >= 1: {line}"
            )));
        }
        let uidl = uidl_raw.trim();
        if uidl.is_empty() {
            return Err(Pop3Error::Protocol(format!(
                "missing UIDL value for message {msg_num}"
            )));
        }
        entries.push((msg_num, uidl.to_string()));
    }
    Ok(entries)
}

async fn negotiate_starttls(
    mut tcp: TcpStream,
    host: &str,
    port: u16,
) -> Result<TcpStream, Pop3Error> {
    let greeting = read_unbuffered_line(&mut tcp).await?;
    match parse_status_line(&greeting)? {
        StatusLine::Ok(_) => {}
        StatusLine::Err(detail) => {
            return Err(Pop3Error::Connection(format!(
                "POP3 server {host}:{port} rejected connection before STLS: {detail}"
            )));
        }
    }

    tcp.write_all(b"STLS\r\n")
        .await
        .map_err(|err| Pop3Error::Connection(err.to_string()))?;
    tcp.flush()
        .await
        .map_err(|err| Pop3Error::Connection(err.to_string()))?;

    let stls_reply = read_unbuffered_line(&mut tcp).await?;
    match parse_status_line(&stls_reply)? {
        StatusLine::Ok(_) => {}
        StatusLine::Err(detail) => {
            return Err(Pop3Error::Connection(format!(
                "POP3 server {host}:{port} refused STLS ({detail}); refusing to fall back to \
                 plaintext"
            )));
        }
    }

    drain_pre_tls_bytes(&tcp, host, port)?;
    Ok(tcp)
}

async fn read_unbuffered_line(tcp: &mut TcpStream) -> Result<Vec<u8>, Pop3Error> {
    let mut line = Vec::new();
    let mut byte = [0u8; 1];
    loop {
        let read = tcp
            .read(&mut byte)
            .await
            .map_err(|err| Pop3Error::Connection(err.to_string()))?;
        if read == 0 {
            return Err(Pop3Error::Connection(
                "POP3 server closed connection during STLS negotiation".to_string(),
            ));
        }
        line.push(byte[0]);
        if line.len() > MAX_STATUS_LINE_BYTES {
            return Err(Pop3Error::Connection(
                "POP3 server sent an oversized line during STLS negotiation".to_string(),
            ));
        }
        if byte[0] == b'\n' {
            return Ok(line);
        }
    }
}

fn drain_pre_tls_bytes(tcp: &TcpStream, host: &str, port: u16) -> Result<(), Pop3Error> {
    let mut trash = [0u8; 4096];
    let mut discarded = 0usize;
    loop {
        match tcp.try_read(&mut trash) {
            Ok(0) => {
                return Err(Pop3Error::Connection(
                    "POP3 server closed the connection during STLS negotiation".to_string(),
                ));
            }
            Ok(n) => {
                discarded = discarded.saturating_add(n);
                if discarded > MAX_PRE_TLS_DISCARD_BYTES {
                    return Err(Pop3Error::Connection(
                        "POP3 server sent oversized pre-TLS data after STLS reply".to_string(),
                    ));
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => break,
            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(err) => return Err(Pop3Error::Connection(err.to_string())),
        }
    }
    if discarded > 0 {
        tracing::warn!(
            host,
            port,
            discarded_bytes = discarded,
            "discarded unexpected pre-TLS bytes received after POP3 STLS reply"
        );
    }
    Ok(())
}

async fn tls_handshake(
    host: &str,
    port: u16,
    tcp: TcpStream,
    verify: Verify,
) -> Result<async_native_tls::TlsStream<TcpStream>, Pop3Error> {
    let mut connector = async_native_tls::TlsConnector::new();
    if !matches!(verify, Verify::System) {
        connector = connector
            .danger_accept_invalid_certs(true)
            .danger_accept_invalid_hostnames(true);
    }
    let stream = connector.connect(host, tcp).await.map_err(|err| {
        Pop3Error::Connection(format!(
            "POP3 TLS handshake with {host}:{port} failed: {err}"
        ))
    })?;
    if let Verify::Pinned(expected) = verify {
        let actual = peer_fingerprint(&stream)?;
        if !actual.matches(&expected) {
            return Err(Pop3Error::Connection(format!(
                "the certificate presented by {host}:{port} (SHA-256 {actual}) does not match \
                 tls_cert_sha256 ({expected})"
            )));
        }
    }
    Ok(stream)
}

fn peer_fingerprint(
    stream: &async_native_tls::TlsStream<TcpStream>,
) -> Result<CertFingerprint, Pop3Error> {
    let certificate = stream
        .peer_certificate()
        .map_err(|err| Pop3Error::Connection(format!("reading server certificate: {err}")))?
        .ok_or_else(|| {
            Pop3Error::Connection("the POP3 server presented no certificate".to_string())
        })?;
    let der = certificate
        .to_der()
        .map_err(|err| Pop3Error::Connection(format!("encoding server certificate: {err}")))?;
    Ok(CertFingerprint::of_der(&der))
}

#[cfg(test)]
#[expect(clippy::unwrap_used, reason = "tests unwrap fixture setup")]
mod tests {
    use super::*;
    use tokio::net::TcpListener;

    #[test]
    fn dot_unstuff_handles_stuffed_lines_terminator_and_raw_bytes() {
        assert_eq!(dot_unstuff_line(b".\r\n"), None);
        assert_eq!(dot_unstuff_line(b".\n"), None);
        assert_eq!(dot_unstuff_line(b"..foo\r\n"), Some(b".foo\r\n".as_slice()));
        assert_eq!(dot_unstuff_line(b"..\r\n"), Some(b".\r\n".as_slice()));
        assert_eq!(
            dot_unstuff_line(b"...bar\r\n"),
            Some(b"..bar\r\n".as_slice())
        );
        assert_eq!(
            dot_unstuff_line(b"plain\r\n"),
            Some(b"plain\r\n".as_slice())
        );
        assert_eq!(
            dot_unstuff_line(b"..Caf\xe9\r\n"),
            Some(b".Caf\xe9\r\n".as_slice())
        );
    }

    #[test]
    fn cert_fingerprint_parses_hex_with_colons_and_matches_constant_time() {
        let fp = CertFingerprint::of_der(b"example-der-cert");
        let hex = fp.to_string();
        assert_eq!(hex.len(), 64);
        let with_colons = hex
            .as_bytes()
            .chunks(2)
            .map(|c| std::str::from_utf8(c).unwrap())
            .collect::<Vec<_>>()
            .join(":")
            .to_uppercase();
        let parsed = CertFingerprint::parse(&with_colons).unwrap();
        assert!(fp.matches(&parsed));
        assert!(CertFingerprint::parse("too-short").is_err());
        assert!(CertFingerprint::parse(&"z".repeat(64)).is_err());
    }

    #[tokio::test]
    async fn starttls_refuses_downgrade_when_server_returns_err() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            socket.write_all(b"+OK mock POP3 ready\r\n").await.unwrap();
            let mut buf = [0u8; 6];
            socket.read_exact(&mut buf).await.unwrap();
            assert_eq!(&buf, b"STLS\r\n");
            socket
                .write_all(b"-ERR STLS not supported\r\n")
                .await
                .unwrap();
        });

        let config = Pop3Config::new("127.0.0.1", port, "alice", "secret")
            .with_tls_mode(Pop3TlsMode::Starttls);
        let err = Pop3Client::connect(&config)
            .await
            .expect_err("STLS -ERR must fail closed");
        assert!(matches!(err, Pop3Error::Connection(_)));
        assert!(err.to_string().contains("STLS"));
        server.await.unwrap();
    }

    #[tokio::test]
    async fn client_dot_unstuffs_retr_payload_and_preserves_non_utf8_bytes() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            socket.write_all(b"+OK mock POP3 ready\r\n").await.unwrap();
            let mut reader = BufReader::new(&mut socket);
            let mut line = String::new();
            loop {
                line.clear();
                let n = reader.read_line(&mut line).await.unwrap();
                if n == 0 {
                    break;
                }
                let cmd = line.trim_end();
                if cmd == "RETR 1" {
                    let wire = b"+OK message follows\r\nSubject: Test\r\n\r\n..foo\r\n..\r\nCaf\xe9\r\n.\r\n";
                    reader.get_mut().write_all(wire).await.unwrap();
                } else if cmd == "QUIT" {
                    reader.get_mut().write_all(b"+OK bye\r\n").await.unwrap();
                    break;
                } else {
                    reader.get_mut().write_all(b"+OK\r\n").await.unwrap();
                }
            }
        });

        let config = Pop3Config::new("127.0.0.1", port, "", "")
            .with_tls_mode(Pop3TlsMode::None)
            .with_auth_required(false);
        let mut client = Pop3Client::connect(&config).await.unwrap();
        let raw = client.retr(1).await.unwrap();
        client.quit().await.unwrap();
        server.await.unwrap();

        assert_eq!(raw, b"Subject: Test\r\n\r\n.foo\r\n.\r\nCaf\xe9\r\n");
    }
}
