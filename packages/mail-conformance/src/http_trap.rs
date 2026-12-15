//! Loopback HTTP/HTTPS trap server for zero-egress privacy checks and RFC 8058 POST verification.

use crate::tls::LoopbackTls;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use tokio::io::{
    AsyncBufRead, AsyncBufReadExt, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader,
};
use tokio::net::TcpListener;
use tokio::task::JoinHandle;

/// One HTTP/HTTPS request observed by the loopback trap server.
#[derive(Debug, Clone)]
pub struct CapturedHttpRequest {
    pub method: String,
    pub path: String,
    pub headers: BTreeMap<String, String>,
    pub body: String,
}

/// Handle to a running loopback HTTP or HTTPS trap server.
pub struct HttpTrapHandle {
    pub port: u16,
    pub is_tls: bool,
    requests: Arc<Mutex<Vec<CapturedHttpRequest>>>,
    task: JoinHandle<()>,
}

impl HttpTrapHandle {
    pub async fn start() -> std::io::Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let port = listener.local_addr()?.port();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let shared = Arc::clone(&requests);
        let task = tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let conn_store = Arc::clone(&shared);
                tokio::spawn(async move {
                    let (read_half, writer) = tokio::io::split(stream);
                    let _ = handle_http_conn(BufReader::new(read_half), writer, conn_store).await;
                });
            }
        });
        Ok(Self {
            port,
            is_tls: false,
            requests,
            task,
        })
    }

    pub async fn start_tls(tls: LoopbackTls) -> std::io::Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let port = listener.local_addr()?.port();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let shared = Arc::clone(&requests);
        let task = tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let conn_store = Arc::clone(&shared);
                let acceptor = tls.acceptor.clone();
                tokio::spawn(async move {
                    if let Ok(tls_stream) = acceptor.accept(stream).await {
                        let (read_half, writer) = tokio::io::split(tls_stream);
                        let _ =
                            handle_http_conn(BufReader::new(read_half), writer, conn_store).await;
                    }
                });
            }
        });
        Ok(Self {
            port,
            is_tls: true,
            requests,
            task,
        })
    }

    pub fn base_url(&self) -> String {
        let scheme = if self.is_tls { "https" } else { "http" };
        format!("{scheme}://127.0.0.1:{}", self.port)
    }

    pub fn requests(&self) -> Vec<CapturedHttpRequest> {
        self.requests.lock().map(|g| g.clone()).unwrap_or_default()
    }

    pub fn clear(&self) {
        if let Ok(mut g) = self.requests.lock() {
            g.clear();
        }
    }
}

impl Drop for HttpTrapHandle {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn handle_http_conn<R, W>(
    mut reader: R,
    mut writer: W,
    store: Arc<Mutex<Vec<CapturedHttpRequest>>>,
) -> std::io::Result<()>
where
    R: AsyncBufRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let mut req_line = String::new();
    let n = reader.read_line(&mut req_line).await?;
    if n == 0 {
        return Ok(());
    }
    let mut parts = req_line.split_whitespace();
    let method = parts.next().unwrap_or("GET").to_string();
    let path = parts.next().unwrap_or("/").to_string();

    let mut headers = BTreeMap::new();
    let mut content_length = 0usize;
    let mut line = String::new();
    loop {
        line.clear();
        let read = reader.read_line(&mut line).await?;
        if read == 0 || line == "\r\n" || line == "\n" {
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            let key = k.trim().to_ascii_lowercase();
            let val = v.trim().to_string();
            if key == "content-length" {
                content_length = val.parse::<usize>().unwrap_or(0).min(1024 * 1024);
            }
            headers.insert(key, val);
        }
    }

    let mut body_bytes = vec![0u8; content_length];
    if content_length > 0 {
        let _ = reader.read_exact(&mut body_bytes).await;
    }
    let body = String::from_utf8_lossy(&body_bytes).into_owned();

    if let Ok(mut guard) = store.lock() {
        guard.push(CapturedHttpRequest {
            method,
            path,
            headers,
            body,
        });
    }

    let resp = b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: 2\r\nConnection: close\r\n\r\nOK";
    let _ = writer.write_all(resp).await;
    let _ = writer.flush().await;
    Ok(())
}
