//! Out-of-process JSON-over-stdio driver client.

use crate::protocol::{
    DraftInput, DraftResult, DriverCapabilities, DriverRequest, DriverResponse, MessageDetail,
    MessageSummary, MutationAction, ReplyInput, SendInput, SetupParams, ThreadView,
};
use serde::de::DeserializeOwned;
use std::process::Stdio;
use std::time::Duration;
use thiserror::Error;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};

const OP_TIMEOUT: Duration = Duration::from_secs(45);

#[derive(Debug, Error)]
pub enum DriverError {
    #[error("failed to spawn driver `{cmd}`: {source}")]
    Spawn {
        cmd: String,
        #[source]
        source: std::io::Error,
    },
    #[error("driver I/O error on `{op}`: {source}")]
    Io {
        op: &'static str,
        #[source]
        source: std::io::Error,
    },
    #[error("driver timed out on `{op}` after {}s", OP_TIMEOUT.as_secs())]
    Timeout { op: &'static str },
    #[error("driver closed stdout unexpectedly on `{op}`")]
    UnexpectedEof { op: &'static str },
    #[error("invalid JSON from driver on `{op}`: {message} (raw: {raw})")]
    InvalidJson {
        op: &'static str,
        message: String,
        raw: String,
    },
    #[error("driver reported error on `{op}`: {message}")]
    Remote { op: &'static str, message: String },
}

/// Live subprocess handle speaking the `mail-conformance` JSON-lines protocol.
pub struct DriverProcess {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

impl DriverProcess {
    pub fn spawn(command_line: &str) -> Result<Self, DriverError> {
        let mut child = Command::new("sh")
            .arg("-c")
            .arg(command_line)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .map_err(|source| DriverError::Spawn {
                cmd: command_line.to_string(),
                source,
            })?;
        let stdin = child.stdin.take().ok_or_else(|| DriverError::Io {
            op: "spawn",
            source: std::io::Error::other("missing child stdin"),
        })?;
        let stdout = child.stdout.take().ok_or_else(|| DriverError::Io {
            op: "spawn",
            source: std::io::Error::other("missing child stdout"),
        })?;
        Ok(Self {
            child,
            stdin,
            stdout: BufReader::new(stdout),
        })
    }

    pub async fn call<T: DeserializeOwned>(
        &mut self,
        op: &'static str,
        req: &DriverRequest,
    ) -> Result<T, DriverError> {
        let mut payload = serde_json::to_string(req).map_err(|e| DriverError::InvalidJson {
            op,
            message: e.to_string(),
            raw: String::new(),
        })?;
        payload.push('\n');
        tokio::time::timeout(OP_TIMEOUT, self.stdin.write_all(payload.as_bytes()))
            .await
            .map_err(|_| DriverError::Timeout { op })?
            .map_err(|source| DriverError::Io { op, source })?;
        tokio::time::timeout(OP_TIMEOUT, self.stdin.flush())
            .await
            .map_err(|_| DriverError::Timeout { op })?
            .map_err(|source| DriverError::Io { op, source })?;

        let mut line = String::new();
        let n = tokio::time::timeout(OP_TIMEOUT, self.stdout.read_line(&mut line))
            .await
            .map_err(|_| DriverError::Timeout { op })?
            .map_err(|source| DriverError::Io { op, source })?;
        if n == 0 {
            return Err(DriverError::UnexpectedEof { op });
        }
        let trimmed = line.trim();
        let resp: DriverResponse =
            serde_json::from_str(trimmed).map_err(|e| DriverError::InvalidJson {
                op,
                message: e.to_string(),
                raw: trimmed.to_string(),
            })?;
        if !resp.ok {
            return Err(DriverError::Remote {
                op,
                message: resp
                    .error
                    .unwrap_or_else(|| "unknown driver error".to_string()),
            });
        }
        serde_json::from_value(resp.result).map_err(|e| DriverError::InvalidJson {
            op,
            message: e.to_string(),
            raw: trimmed.to_string(),
        })
    }

    pub async fn capabilities(&mut self) -> Result<DriverCapabilities, DriverError> {
        self.call("capabilities", &DriverRequest::Capabilities)
            .await
    }

    pub async fn setup(&mut self, params: SetupParams) -> Result<(), DriverError> {
        let _: serde_json::Value = self.call("setup", &DriverRequest::Setup(params)).await?;
        Ok(())
    }

    pub async fn sync(&mut self) -> Result<(), DriverError> {
        let _: serde_json::Value = self.call("sync", &DriverRequest::Sync).await?;
        Ok(())
    }

    pub async fn list_messages(
        &mut self,
        folder: Option<String>,
    ) -> Result<Vec<MessageSummary>, DriverError> {
        self.call("list_messages", &DriverRequest::ListMessages { folder })
            .await
    }

    pub async fn read_message(&mut self, id: String) -> Result<MessageDetail, DriverError> {
        self.call("read_message", &DriverRequest::ReadMessage { id })
            .await
    }

    pub async fn list_threads(&mut self) -> Result<Vec<ThreadView>, DriverError> {
        self.call("list_threads", &DriverRequest::ListThreads).await
    }

    pub async fn search(&mut self, query: String) -> Result<Vec<MessageSummary>, DriverError> {
        self.call("search", &DriverRequest::Search { query }).await
    }

    pub async fn mutate(&mut self, id: String, action: MutationAction) -> Result<(), DriverError> {
        let _: serde_json::Value = self
            .call("mutate", &DriverRequest::Mutate { id, action })
            .await?;
        Ok(())
    }

    pub async fn save_draft(&mut self, draft: DraftInput) -> Result<DraftResult, DriverError> {
        self.call("save_draft", &DriverRequest::SaveDraft(draft))
            .await
    }

    pub async fn send(&mut self, msg: SendInput) -> Result<(), DriverError> {
        let _: serde_json::Value = self.call("send", &DriverRequest::Send(msg)).await?;
        Ok(())
    }

    pub async fn reply(&mut self, reply: ReplyInput) -> Result<(), DriverError> {
        let _: serde_json::Value = self.call("reply", &DriverRequest::Reply(reply)).await?;
        Ok(())
    }

    pub async fn teardown(mut self) {
        let _ = self
            .call::<serde_json::Value>("teardown", &DriverRequest::Teardown)
            .await;
        let _ = self.child.kill().await;
    }
}
