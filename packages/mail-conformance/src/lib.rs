//! Black-box, cross-app email client conformance suite.
//!
//! `mail-conformance` drives any email client through a thin JSON-over-stdio driver
//! against harness-owned loopback IMAP4rev1/rev2, SMTP, POP3, JMAP, TLS, and HTTP trap
//! servers, checks 100 RFC-traced wire and local-state invariants, and generates
//! side-by-side comparison scorecards.

pub mod cases;
pub mod corpus;
pub mod driver;
pub mod fixtures;
pub mod http_trap;
pub mod imap_server;
pub mod jmap_server;
pub mod mailbox;
pub mod pop3_server;
pub mod protocol;
pub mod report;
pub mod runner;
pub mod smtp_server;
pub mod tls;
