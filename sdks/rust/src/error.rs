use crate::connection::ClientError;
use crate::selected_daemon::SELECTION_CHANGED_MESSAGE;
use crate::types::IpcErrorKind;
use std::io::ErrorKind;
use std::time::Duration;

/// Why a call to the daemon failed.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// No daemon could be reached, or started when [`Launch`](crate::Launch)
    /// allows it. Nothing was sent.
    #[error("{message}")]
    Unavailable { message: String },

    /// The connection was lost during the call. A change may have applied.
    #[error("{message}")]
    Disconnected { message: String },

    /// The daemon did not answer in time. A change may have applied.
    #[error("daemon did not respond within {}s — the request may or may not have been applied", after.as_secs())]
    Timeout { after: Duration },

    /// The saved connection changed, which ends the session. Open a new one.
    #[error("{SELECTION_CHANGED_MESSAGE}")]
    SelectionChanged,

    /// The daemon refused the operation or could not complete it.
    #[error("{message}")]
    Daemon {
        message: String,
        /// The class of failure.
        kind: IpcErrorKind,
        /// A stable identifier for the exact failure.
        code: String,
        /// Whether the daemon expects a later attempt to work.
        retryable: bool,
        details: Option<serde_json::Value>,
    },

    /// The daemon and this SDK do not speak the same protocol.
    #[error("{message}")]
    Incompatible { message: String },

    /// The daemon answered with something else than the operation's reply.
    #[error("unexpected response to {operation}")]
    UnexpectedReply { operation: &'static str },

    /// The session does not know which workspace it belongs to, so it cannot
    /// run an operation on private work.
    #[error("{message}")]
    NoWorkspace { message: String },

    /// Something on this machine failed: a file, a journal or the
    /// configuration.
    #[error("{message}")]
    Local { message: String },

    /// The session has ended.
    #[error("the mxr session has ended")]
    SessionEnded,
}

impl Error {
    pub(crate) fn unavailable(message: impl ToString) -> Self {
        Self::Unavailable {
            message: message.to_string(),
        }
    }

    pub(crate) fn local(message: impl ToString) -> Self {
        Self::Local {
            message: message.to_string(),
        }
    }

    /// Whether the connection is gone, so a new one could succeed.
    pub(crate) fn lost_connection(&self) -> bool {
        matches!(self, Self::Disconnected { .. } | Self::Unavailable { .. })
    }
}

fn is_disconnect(kind: ErrorKind) -> bool {
    matches!(
        kind,
        ErrorKind::BrokenPipe
            | ErrorKind::ConnectionAborted
            | ErrorKind::ConnectionRefused
            | ErrorKind::ConnectionReset
            | ErrorKind::NotConnected
            | ErrorKind::UnexpectedEof
    )
}

impl From<ClientError> for Error {
    fn from(error: ClientError) -> Self {
        match error {
            ClientError::Closed => Self::Disconnected {
                message: "Connection closed. The running daemon may be using an incompatible protocol. Restart the daemon after upgrading.".into(),
            },
            ClientError::Io(source) if is_disconnect(source.kind()) => Self::Disconnected {
                message: source.to_string(),
            },
            ClientError::Io(source) if source.kind() == ErrorKind::InvalidData => {
                Self::Incompatible {
                    message: describe_undecodable(source.to_string()),
                }
            }
            ClientError::Io(source) => Self::local(source),
            ClientError::Connect { source, .. } => Self::unavailable(source),
            ClientError::Transport(error) => Self::unavailable(error),
            ClientError::Daemon {
                message,
                kind,
                retryable,
                code,
                details,
            } => Self::Daemon {
                message,
                kind,
                code,
                retryable,
                details,
            },
            ClientError::UnexpectedFrame {
                frame_id,
                expected_id,
                ..
            } => Self::Incompatible {
                message: format!(
                    "IPC protocol error: unexpected frame id {frame_id} while awaiting response {expected_id}"
                ),
            },
            ClientError::Timeout(after) => Self::Timeout { after },
            ClientError::DaemonIncompatible { message } => Self::Incompatible { message },
            ClientError::SelectionChanged => Self::SelectionChanged,
        }
    }
}

fn describe_undecodable(message: String) -> String {
    if message.contains("unknown variant") || message.contains("missing field") {
        format!("IPC protocol mismatch: {message}. Restart the daemon after upgrading.")
    } else {
        message
    }
}

impl From<Error> for mxr_core::MxrError {
    fn from(error: Error) -> Self {
        Self::Ipc(error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io;

    #[test]
    fn only_a_lost_connection_asks_for_a_new_one() {
        let daemon = ClientError::Daemon {
            message: "connection closed".into(),
            kind: IpcErrorKind::Provider,
            retryable: true,
            code: "provider".into(),
            details: None,
        };
        let cases = [
            (ClientError::Closed, true),
            (ClientError::Io(ErrorKind::BrokenPipe.into()), true),
            (ClientError::Io(ErrorKind::ConnectionReset.into()), true),
            (ClientError::Io(ErrorKind::ConnectionRefused.into()), true),
            (ClientError::Io(ErrorKind::UnexpectedEof.into()), true),
            (ClientError::Io(ErrorKind::InvalidData.into()), false),
            (
                ClientError::Io(io::Error::other("the broken pipe report is unreadable")),
                false,
            ),
            (
                ClientError::Connect {
                    path: "/nowhere/mxr.sock".into(),
                    source: ErrorKind::NotFound.into(),
                },
                true,
            ),
            (
                ClientError::Transport(mxr_transport::TransportError::Connect {
                    endpoint: "tcp://127.0.0.1:1".into(),
                    source: ErrorKind::ConnectionRefused.into(),
                }),
                true,
            ),
            (daemon, false),
            (
                ClientError::UnexpectedFrame {
                    frame_id: 4,
                    expected_id: 5,
                    is_response: true,
                },
                false,
            ),
            (ClientError::Timeout(Duration::from_secs(1)), false),
            (
                ClientError::DaemonIncompatible {
                    message: "connection closed".into(),
                },
                false,
            ),
            (ClientError::SelectionChanged, false),
        ];
        for (error, expected) in cases {
            let described = format!("{error:?}");
            assert_eq!(
                Error::from(error).lost_connection(),
                expected,
                "{described}"
            );
        }
    }
}
