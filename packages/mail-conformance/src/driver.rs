//! Out-of-process JSON-over-stdio driver client.

use crate::protocol::{
    DownloadedAttachment, DraftInput, DraftReceipt, DriverCapabilities, DriverRequest,
    DriverResponse, FolderSummary, ForwardInput, MboxExport, MessageDetail, MessageSummary,
    MutationAction, ReplyInput, SendInput, SetupParams, ThreadView,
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

    pub async fn download_attachment(
        &mut self,
        message_id: String,
        filename: String,
    ) -> Result<DownloadedAttachment, DriverError> {
        self.call(
            "download_attachment",
            &DriverRequest::DownloadAttachment {
                message_id,
                filename,
            },
        )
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

    pub async fn set_keywords(
        &mut self,
        id: String,
        keywords: Vec<String>,
    ) -> Result<(), DriverError> {
        let _: serde_json::Value = self
            .call("set_keywords", &DriverRequest::SetKeywords { id, keywords })
            .await?;
        Ok(())
    }

    pub async fn list_folders(&mut self) -> Result<Vec<FolderSummary>, DriverError> {
        self.call("list_folders", &DriverRequest::ListFolders).await
    }

    pub async fn create_folder(&mut self, name: String) -> Result<(), DriverError> {
        let _: serde_json::Value = self
            .call("create_folder", &DriverRequest::CreateFolder { name })
            .await?;
        Ok(())
    }

    pub async fn rename_folder(
        &mut self,
        old_name: String,
        new_name: String,
    ) -> Result<(), DriverError> {
        let _: serde_json::Value = self
            .call(
                "rename_folder",
                &DriverRequest::RenameFolder { old_name, new_name },
            )
            .await?;
        Ok(())
    }

    pub async fn delete_folder(&mut self, name: String) -> Result<(), DriverError> {
        let _: serde_json::Value = self
            .call("delete_folder", &DriverRequest::DeleteFolder { name })
            .await?;
        Ok(())
    }

    pub async fn move_message(
        &mut self,
        id: String,
        destination: String,
    ) -> Result<(), DriverError> {
        let _: serde_json::Value = self
            .call(
                "move_message",
                &DriverRequest::MoveMessage { id, destination },
            )
            .await?;
        Ok(())
    }

    pub async fn save_draft(&mut self, draft: DraftInput) -> Result<DraftReceipt, DriverError> {
        self.call("save_draft", &DriverRequest::SaveDraft(draft))
            .await
    }

    pub async fn update_draft(
        &mut self,
        draft_id: String,
        draft: DraftInput,
    ) -> Result<DraftReceipt, DriverError> {
        self.call(
            "update_draft",
            &DriverRequest::UpdateDraft { draft_id, draft },
        )
        .await
    }

    pub async fn delete_draft(&mut self, draft_id: String) -> Result<(), DriverError> {
        let _: serde_json::Value = self
            .call("delete_draft", &DriverRequest::DeleteDraft { draft_id })
            .await?;
        Ok(())
    }

    pub async fn send(&mut self, msg: SendInput) -> Result<(), DriverError> {
        let _: serde_json::Value = self.call("send", &DriverRequest::Send(msg)).await?;
        Ok(())
    }

    pub async fn reply(&mut self, reply: ReplyInput) -> Result<(), DriverError> {
        let _: serde_json::Value = self.call("reply", &DriverRequest::Reply(reply)).await?;
        Ok(())
    }

    pub async fn reply_all(&mut self, reply: ReplyInput) -> Result<(), DriverError> {
        let _: serde_json::Value = self
            .call("reply_all", &DriverRequest::ReplyAll(reply))
            .await?;
        Ok(())
    }

    pub async fn forward(&mut self, fwd: ForwardInput) -> Result<(), DriverError> {
        let _: serde_json::Value = self.call("forward", &DriverRequest::Forward(fwd)).await?;
        Ok(())
    }

    pub async fn unsubscribe_execute(&mut self, message_id: String) -> Result<(), DriverError> {
        let _: serde_json::Value = self
            .call(
                "unsubscribe_execute",
                &DriverRequest::UnsubscribeExecute { message_id },
            )
            .await?;
        Ok(())
    }

    pub async fn export_mbox(&mut self, folder: Option<String>) -> Result<MboxExport, DriverError> {
        self.call("export_mbox", &DriverRequest::ExportMbox { folder })
            .await
    }

    pub async fn reply_invite(
        &mut self,
        message_id: String,
        status: String,
    ) -> Result<(), DriverError> {
        let _: serde_json::Value = self
            .call(
                "reply_invite",
                &DriverRequest::ReplyInvite { message_id, status },
            )
            .await?;
        Ok(())
    }

    pub async fn idle_check(&mut self, timeout_ms: u64) -> Result<(), DriverError> {
        let _: serde_json::Value = self
            .call("idle_check", &DriverRequest::IdleCheck { timeout_ms })
            .await?;
        Ok(())
    }

    pub async fn teardown(mut self) {
        let _ = self
            .call::<serde_json::Value>("teardown", &DriverRequest::Teardown)
            .await;
        let _ = self.child.kill().await;
    }
}
