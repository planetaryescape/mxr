//! Error types for the POP3 provider adapter.

/// Errors returned by the POP3 client, configuration validation, and parser.
#[derive(Debug, thiserror::Error)]
pub enum Pop3Error {
    /// Server rejected credentials (`USER`/`PASS`).
    #[error("POP3 authentication failed: {0}")]
    Auth(String),
    /// TCP, TLS, certificate pinning, or STARTTLS negotiation failure.
    #[error("POP3 connection error: {0}")]
    Connection(String),
    /// Unexpected or negative POP3 wire response.
    #[error("POP3 protocol error: {0}")]
    Protocol(String),
    /// Failed to parse a fetched RFC 5322 message or attachment.
    #[error("POP3 parse error: {0}")]
    Parse(String),
    /// Network or command deadline exceeded.
    #[error("POP3 timeout: {0}")]
    Timeout(String),
    /// Invalid POP3 account configuration.
    #[error("POP3 configuration error: {0}")]
    Config(String),
    /// Underlying socket I/O error.
    #[error("POP3 IO error: {0}")]
    Io(#[from] std::io::Error),
}

impl From<Pop3Error> for mxr_core::error::MxrError {
    fn from(error: Pop3Error) -> Self {
        match error {
            Pop3Error::Auth(_) => Self::ProviderAuth(error.to_string()),
            other => Self::Provider(other.to_string()),
        }
    }
}
