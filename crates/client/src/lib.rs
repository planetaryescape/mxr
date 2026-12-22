//! Rust SDK for the mxr mail daemon.
//!
//! [`Mxr`] is a session with a running daemon. It owns the connection: it
//! reconnects after a loss, bounds each request, retries reads that are safe
//! to repeat and never repeats a change. Clone it freely; clones share the
//! session.
//!
//! ```no_run
//! use mxr_client::{ops, Mxr};
//!
//! # async fn demo() -> Result<(), mxr_client::Error> {
//! let mxr = Mxr::connect().await?;
//!
//! for account in mxr.call(ops::ListAccounts).await? {
//!     println!("{}", account.email);
//! }
//! let unread = mxr.call(ops::Search::new("is:unread").limit(10)).await?;
//! println!("{} unread, more: {}", unread.results.len(), unread.has_more);
//! # Ok(())
//! # }
//! ```
//!
//! - [`ops`] has one typed value for each daemon operation.
//! - [`types`] has the mail types operations take and return, and [`replies`]
//!   the answers with more than one value.
//! - [`Mxr::events`] streams new mail, sync progress and connection changes.
//! - The `test-util` feature adds `testing`, a scripted daemon for app tests.

#![cfg_attr(not(feature = "internal"), allow(dead_code, unused_imports))]

#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct Readme;

macro_rules! internal {
    ($($name:ident),+ $(,)?) => {
        $(
            #[cfg(feature = "internal")]
            pub mod $name;
            #[cfg(not(feature = "internal"))]
            mod $name;
        )+
    };
}

internal!(
    daemon_process,
    process_probe,
    remote_connection,
    selected_daemon
);

mod archive;
mod attachment_transfer;
mod connection;
mod draft_attachment_upload;
mod error;
pub mod ops;
pub mod replies;
mod request_timeout;
mod selection_recovery;
mod session;
#[cfg(any(test, feature = "test-util"))]
pub mod testing;
pub mod types;

pub use archive::ArchiveJournal;
pub use attachment_transfer::DownloadedAttachment;
pub use error::Error;
pub use mxr_transport::TransportAddr;
pub use ops::{Command, Operation};
pub use selected_daemon::SelectedDaemonTarget;
pub use session::{Builder, ConnectionState, Event, Events, Launch, Mxr};
pub use types::Reply;

#[cfg(feature = "standalone-dev")]
pub use connection::{enable_standalone_dev_client, verify_standalone_dev_profile};

#[cfg(not(feature = "internal"))]
use connection::*;
#[cfg(feature = "internal")]
pub use {
    attachment_transfer::download_attachment_to, connection::*,
    mxr_transport::DECLARATION_PIPELINING_HEADER, request_timeout::cli_request_timeout,
};
