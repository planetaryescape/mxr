//! Loopback RFC 5321 SMTP server that captures raw wire transactions for assertions.

use std::sync::{Arc, Mutex};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;

/// One complete SMTP transaction captured on the wire.
#[derive(Debug, Clone)]
pub struct CapturedTransmission {
    pub mail_from: String,
    pub rcpt_to: Vec<String>,
    pub raw_data: Vec<u8>,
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
    transmissions: Arc<Mutex<Vec<CapturedTransmission>>>,
    task: JoinHandle<()>,
}

impl SmtpServerHandle {
    pub async fn start() -> std::io::Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let port = listener.local_addr()?.port();
        let transmissions = Arc::new(Mutex::new(Vec::new()));
        let store = Arc::clone(&transmissions);
        let task = tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let conn_store = Arc::clone(&store);
                tokio::spawn(async move {
                    let _ = handle_smtp_client(stream, conn_store).await;
                });
            }
        });
        Ok(Self {
            port,
            transmissions,
            task,
        })
    }

    pub fn transmissions(&self) -> Vec<CapturedTransmission> {
        self.transmissions
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    pub fn clear(&self) {
        if let Ok(mut g) = self.transmissions.lock() {
            g.clear();
        }
    }
}

impl Drop for SmtpServerHandle {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn handle_smtp_client(
    stream: TcpStream,
    store: Arc<Mutex<Vec<CapturedTransmission>>>,
) -> std::io::Result<()> {
    let (read_half, mut writer) = stream.into_split();
    let mut reader = BufReader::new(read_half);

    writer
        .write_all(b"220 mail-conformance.local ESMTP ready\r\n")
        .await?;
    writer.flush().await?;

    let mut mail_from: Option<String> = None;
    let mut rcpt_to: Vec<String> = Vec::new();
    let mut line = String::new();

    loop {
        line.clear();
        let n = reader.read_line(&mut line).await?;
        if n == 0 {
            break;
        }
        let trimmed = line.trim_end_matches(['\r', '\n']);
        let upper = trimmed.to_ascii_uppercase();

        if upper.starts_with("EHLO") {
            writer
                .write_all(
                    b"250-mail-conformance.local\r\n250-PIPELINING\r\n250-8BITMIME\r\n250-SMTPUTF8\r\n250 AUTH PLAIN LOGIN\r\n",
                )
                .await?;
        } else if upper.starts_with("HELO") {
            writer.write_all(b"250 mail-conformance.local\r\n").await?;
        } else if upper.starts_with("AUTH PLAIN") {
            let rest = trimmed.get(10..).unwrap_or("").trim();
            if rest.is_empty() {
                writer.write_all(b"334 \r\n").await?;
                writer.flush().await?;
                line.clear();
                let _ = reader.read_line(&mut line).await?;
            }
            writer
                .write_all(b"235 2.7.0 Authentication successful\r\n")
                .await?;
        } else if upper.starts_with("AUTH LOGIN") {
            writer.write_all(b"334 VXNlcm5hbWU6\r\n").await?;
            writer.flush().await?;
            line.clear();
            let _ = reader.read_line(&mut line).await?;
            writer.write_all(b"334 UGFzc3dvcmQ6\r\n").await?;
            writer.flush().await?;
            line.clear();
            let _ = reader.read_line(&mut line).await?;
            writer
                .write_all(b"235 2.7.0 Authentication successful\r\n")
                .await?;
        } else if upper.starts_with("MAIL FROM:") {
            let addr = extract_smtp_addr(trimmed.get(10..).unwrap_or(""));
            mail_from = Some(addr);
            rcpt_to.clear();
            writer.write_all(b"250 2.1.0 OK\r\n").await?;
        } else if upper.starts_with("RCPT TO:") {
            let addr = extract_smtp_addr(trimmed.get(8..).unwrap_or(""));
            rcpt_to.push(addr);
            writer.write_all(b"250 2.1.5 OK\r\n").await?;
        } else if upper == "DATA" {
            writer
                .write_all(b"354 Start mail input; end with <CRLF>.<CRLF>\r\n")
                .await?;
            writer.flush().await?;
            let mut raw_data = Vec::new();
            let mut data_line = Vec::new();
            loop {
                data_line.clear();
                let read = reader.read_until(b'\n', &mut data_line).await?;
                if read == 0 {
                    break;
                }
                if data_line == b".\r\n" || data_line == b".\n" {
                    break;
                }
                if data_line.starts_with(b"..") {
                    raw_data.extend_from_slice(&data_line[1..]);
                } else {
                    raw_data.extend_from_slice(&data_line);
                }
            }
            if let Ok(mut guard) = store.lock() {
                guard.push(CapturedTransmission {
                    mail_from: mail_from.take().unwrap_or_default(),
                    rcpt_to: std::mem::take(&mut rcpt_to),
                    raw_data,
                });
            }
            writer.write_all(b"250 2.0.0 OK queued\r\n").await?;
        } else if upper == "RSET" {
            mail_from = None;
            rcpt_to.clear();
            writer.write_all(b"250 2.0.0 OK\r\n").await?;
        } else if upper == "NOOP" {
            writer.write_all(b"250 2.0.0 OK\r\n").await?;
        } else if upper == "QUIT" {
            writer.write_all(b"221 2.0.0 Bye\r\n").await?;
            writer.flush().await?;
            break;
        } else {
            writer
                .write_all(b"500 5.5.1 Command unrecognized\r\n")
                .await?;
        }
        writer.flush().await?;
    }
    Ok(())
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
