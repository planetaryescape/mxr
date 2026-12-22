//! Mail types that operations take and return.

pub use mxr_core::account_identity::*;
pub use mxr_core::id::*;
pub use mxr_core::recovery::*;
pub use mxr_core::remote::*;
pub use mxr_core::types::*;
pub use mxr_core::{
    assessment, mail_evidence, natural_time, ArrivalEvidence, SenderCheck, UnverifiedReason,
};
pub use mxr_protocol::*;

pub use mxr_protocol::ResponseData as Reply;

#[expect(
    unused_imports,
    hidden_glob_reexports,
    reason = "a private import hides the raw wire frames from the glob above"
)]
use mxr_protocol::{IpcCategory, IpcCodec, IpcMessage, IpcPayload, Request, Response};
