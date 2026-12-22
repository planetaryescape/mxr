//! One typed value per daemon operation.
//!
//! Build an operation with its `new` function and setters, then pass it to
//! [`Mxr::call`](crate::Mxr::call). The operation decides the type that comes
//! back:
//!
//! ```no_run
//! use mxr_client::{ops, Mxr};
//!
//! # async fn demo(mxr: Mxr) -> Result<(), mxr_client::Error> {
//! let found = mxr.call(ops::Search::new("from:alice is:unread").limit(20)).await?;
//! println!("{} messages", found.results.len());
//! # Ok(())
//! # }
//! ```

use crate::error::Error;
use crate::types::Reply;

/// A daemon operation and the type of its answer.
///
/// Only this crate implements it.
pub trait Operation: Into<Command> + sealed::Sealed {
    /// What the daemon answers.
    type Output;

    /// The operation's name, for logs and error messages.
    const NAME: &'static str;

    /// Read the answer out of an untyped reply.
    fn decode(reply: Reply) -> Result<Self::Output, Error>;
}

fn unexpected(operation: &'static str, reply: &Reply) -> Error {
    tracing::warn!(operation, ?reply, "unexpected reply");
    Error::UnexpectedReply { operation }
}

mod sealed {
    pub trait Sealed {}
}

macro_rules! param {
    ($t:ty, into) => { impl Into<$t> };
    ($t:ty) => { $t };
}

macro_rules! operation_struct {
    ($(#[$doc:meta])* $name:ident {}) => {
        $(#[$doc])*
        #[derive(Debug, Clone, Copy, Default)]
        pub struct $name;
    };
    (
        $(#[$doc:meta])* $name:ident {
            $(required { $($r:ident : $rt:ty $([$ri:ident])?),+ })?
            $(optional { $($o:ident : $ot:ty $([$oi:ident])?),+ })?
            $(default { $($d:ident : $dt:ty = $dv:expr),+ })?
        }
    ) => {
        $(#[$doc])*
        #[derive(Debug, Clone)]
        pub struct $name {
            $($(pub $r: $rt,)+)?
            $($(pub $o: Option<$ot>,)+)?
            $($(pub $d: $dt,)+)?
        }

        impl $name {
            pub fn new($($($r: $crate::ops::param!($rt $(, $ri)?)),+)?) -> Self {
                Self {
                    $($($r: $r.into(),)+)?
                    $($($o: None,)+)?
                    $($($d: $dv,)+)?
                }
            }

            $($(
                #[must_use]
                pub fn $o(mut self, $o: $crate::ops::param!($ot $(, $oi)?)) -> Self {
                    self.$o = Some($o.into());
                    self
                }
            )+)?

            $($(
                #[must_use]
                pub fn $d(mut self, $d: $dt) -> Self {
                    self.$d = $d;
                    self
                }
            )+)?
        }
    };
}

macro_rules! operations {
    ($(
        $(#[$doc:meta])*
        $name:ident {
            $(required { $($r:ident : $rt:ty $([$ri:ident])?),+ })?
            $(optional { $($o:ident : $ot:ty $([$oi:ident])?),+ })?
            $(default { $($d:ident : $dt:ty = $dv:expr),+ })?
        } -> $output:ty {
            $($reply:pat => $value:expr,)+
        }
    )+) => {
        $(
            $crate::ops::operation_struct! {
                $(#[$doc])* $name {
                    $(required { $($r : $rt $([$ri])?),+ })?
                    $(optional { $($o : $ot $([$oi])?),+ })?
                    $(default { $($d : $dt = $dv),+ })?
                }
            }

            impl From<$name> for Command {
                fn from(operation: $name) -> Self {
                    Self::$name(operation)
                }
            }

            impl $crate::ops::sealed::Sealed for $name {}

            impl $crate::Operation for $name {
                type Output = $output;
                const NAME: &'static str = stringify!($name);

                fn decode(reply: types::Reply) -> Result<$output, $crate::Error> {
                    match reply {
                        $($reply => Ok($value),)+
                        other => Err($crate::ops::unexpected(stringify!($name), &other)),
                    }
                }
            }
        )+

        /// Any operation as one value, for work an app queues before it runs.
        ///
        /// Every operation converts into a command with `into()`. A command is
        /// itself an operation: its answer is the untyped
        /// [`Reply`](crate::types::Reply).
        #[derive(Debug, Clone)]
        pub enum Command {
            $($name($name),)+
        }

        impl Command {
            /// The operation's name, for logs and error messages.
            pub fn name(&self) -> &'static str {
                match self {
                    $(Self::$name(_) => stringify!($name),)+
                }
            }
        }

        impl $crate::ops::sealed::Sealed for Command {}

        impl $crate::Operation for Command {
            type Output = types::Reply;
            const NAME: &'static str = "Command";

            fn decode(reply: types::Reply) -> Result<types::Reply, $crate::Error> {
                Ok(reply)
            }
        }

        impl From<Command> for mxr_protocol::Request {
            fn from(command: Command) -> Self {
                match command {
                    $(Command::$name($name {
                        $($($r,)+)? $($($o,)+)? $($($d,)+)?
                    }) => Self::$name {
                        $($($r,)+)? $($($o,)+)? $($($d,)+)?
                    },)+
                }
            }
        }

        /// Whether `reply` is an answer the SDK accepts for `request`. The
        /// match is exhaustive, so a new request needs an operation here.
        #[cfg(any(test, feature = "internal"))]
        #[expect(unused_variables, reason = "the patterns bind what `decode` moves out")]
        pub fn reply_matches(request: &mxr_protocol::Request, reply: &types::Reply) -> bool {
            use mxr_protocol::Request;
            match request {
                $(Request::$name { .. } => match reply {
                    $($reply => true,)+
                    _ => false,
                },)+
                Request::RemoteRead { request, .. } => reply_matches(request, reply),
                Request::DeclareClient { .. } | Request::RestrictToLocalReads => {
                    matches!(reply, types::Reply::Ack)
                }
                Request::Authenticate { .. } => matches!(reply, types::Reply::Authenticated),
            }
        }
    };
}

use {operation_struct, param};

#[expect(
    clippy::new_without_default,
    clippy::should_implement_trait,
    reason = "one constructor and setter shape serves every operation"
)]
mod table;
pub use table::*;

#[cfg(test)]
mod tests;
