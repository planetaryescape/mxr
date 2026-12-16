//! The requests a `RestrictToLocalReads` connection may send.
//!
//! A strict local read changes no mail, contacts no provider or network
//! (no sync, no body fetch), calls no model and queues no model work, and
//! sends or exports nothing. Writes to mxr's own store, such as seen markers
//! and caches, are allowed. Search must name the lexical mode, because the
//! semantic modes can download an embedding model on their first query. The
//! list is closed: a request not named here is refused, so a new request
//! stays refused until someone checks it. A paired client's requests reach
//! the host wrapped in `RemoteRead`, so the host checks the wrapped request.

use mxr_core::types::SearchMode;
use mxr_protocol::Request;

pub(crate) fn is_restriction(req: &Request) -> bool {
    matches!(unwrap_remote(req), Request::RestrictToLocalReads)
}

pub(crate) fn allows(req: &Request) -> bool {
    match req {
        Request::RemoteRead { request, .. } => {
            matches!(**request, Request::GetRemoteReady) || allows_direct(request)
        }
        direct => allows_direct(direct),
    }
}

fn unwrap_remote(req: &Request) -> &Request {
    match req {
        Request::RemoteRead { request, .. } => request,
        direct => direct,
    }
}

fn allows_direct(req: &Request) -> bool {
    matches!(
        req,
        Request::Ping
            | Request::GetStatus
            | Request::GetDaemonIdentity
            | Request::GetEventChanges { .. }
            | Request::GetSyncStatus { .. }
            | Request::ListAccounts
            | Request::GetArrivals { .. }
            | Request::ListArrivals { .. }
            | Request::GetArrivalModes { .. }
            | Request::ListCorrections { .. }
            | Request::GetTodoRunway { .. }
            | Request::ListTodos { .. }
            | Request::GetTodo { .. }
            | Request::GetTodoCatchup { .. }
            | Request::GetDesk { .. }
            | Request::GetThreadGists {
                generate: false,
                ..
            }
            | Request::GetNow { .. }
            | Request::GetRail { .. }
            | Request::GetModeGuide { .. }
            | Request::GetFreshness { .. }
            | Request::Search {
                mode: Some(SearchMode::Lexical),
                ..
            }
            | Request::Count {
                mode: Some(SearchMode::Lexical),
                ..
            }
            | Request::SearchAggregation {
                mode: Some(SearchMode::Lexical),
                ..
            }
            | Request::ListEnvelopes { .. }
            | Request::ListEnvelopesByIds { .. }
            | Request::GetEnvelope { .. }
            | Request::ListThreads { .. }
            | Request::GetThread { .. }
            | Request::GetThreadPreviews { .. }
            | Request::ListLabels { .. }
            | Request::GetHeaders { .. }
            | Request::ListMessages { .. }
            | Request::GetPerson { .. }
            | Request::ListOwedReplies { .. }
            | Request::GetUpdatesDigest { .. }
            | Request::ListDrafts
            | Request::ListDraftSyncStatuses { .. }
            | Request::GetDraftSyncStatus { .. }
            | Request::ListSnoozed
            | Request::ListSavedSearches
            | Request::GetSemanticStatus
    )
}

pub(crate) fn refusal(req: &Request) -> String {
    format!(
        "Request `{}` refused: this connection is limited to local reads (mxr --local-read)",
        super::request_kind(unwrap_remote(req))
    )
}
