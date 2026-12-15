//! Black-box, cross-app email client conformance suite.
//!
//! `mail-conformance` owns loopback IMAP4rev1 and SMTP wire servers with a
//! shadow mailbox oracle and fault injection, drives any email client through
//! a small JSON-over-stdio driver protocol, and produces JSON, JUnit XML, and
//! multi-app Markdown scorecards.

pub mod corpus;
pub mod driver;
pub mod imap_server;
pub mod mailbox;
pub mod protocol;
pub mod report;
pub mod runner;
pub mod smtp_server;
