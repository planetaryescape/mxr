# A paired iPhone cannot open Activity, most Analytics, Cadence or delivery scan

**Status:** open · **Found:** iPhone parity work for Owed, Focus, Deliveries, Promises, Activity and Analytics

## What is missing

The iPhone app now has the Activity, Analytics and Cadence screens. A phone
paired with a `client-id:secret` key cannot load most of them. The daemon
refuses each request with "Remote operation `…` runs only on the host". The
screens show a plain "opens only on the computer that runs mxr" state and do
not offer a retry. A host-token connection (a token with no colon) loads them.

These requests are in neither `remote_read_allowed` nor a grant list
(`remote_triage_allowed`, `remote_send_allowed`, `remote_ai_allowed`):

- Activity: `ListActivity`, `CountActivity`, `RedactActivity`,
  `PauseActivity`, `ResumeActivity`.
- Analytics: `ListStorageBreakdown`, `ListLargestMessages`, `ListStaleThreads`,
  `ListContactAsymmetry`, `ListContactDecay`, `ListResponseTime`, `Wrapped`,
  `RebuildAnalytics`.
- Cadence: `ListCadenceDrift`, `ListCadenceWatch`, `WatchCadence`,
  `UnwatchCadence`.
- Deliveries: `ScanDeliveries`. The iPhone Deliveries screen has no scan
  control for this reason. Listing, resolve, dismiss and reopen work.

The Subscriptions and Search groups dashboards work from a paired phone,
because `ListSubscriptions` and `SearchAggregation` are read-allowed.

A decision is needed for each group: allow it as a read, put it behind a
grant, or keep it host only. Activity holds a private log of actions, so it may
need its own grant.

## Two smaller server gaps

- **Activity has no undo.** `ActivityEntry` carries no `mutation_id`, so the
  phone cannot undo an action from the log. The web view has no undo either.
- **A resolved promise cannot be reopened.** There is
  `POST /api/v1/mail/commitments/{id}/resolve` and no reopen route, so the
  phone's "Mark done" on a promise has no undo toast.

## Server paths checked

- `crates/protocol/src/remote.rs` (`remote_read_allowed`)
- `crates/protocol/src/remote/workflow_policy.rs`
- `crates/daemon/src/handler/remote.rs` (`grant_denial`)
- `crates/web/src/routes_v6.rs`, `crates/web/src/insight_routes.rs`,
  `crates/web/src/lib.rs` (`ScanDeliveriesRequest`)
- `crates/protocol/src/types.rs` (`ActivityEntry`)
