# A paired iPhone cannot open Activity, most Analytics, Cadence or delivery scan

**Status:** fixed in e36d62739 · **Found:** iPhone parity work for Owed, Focus, Deliveries, Promises, Activity and Analytics · **Fixed:** branch `t3/mxr-ios-r2-remote`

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

## Fix

**Status:** fixed on `t3/mxr-ios-r2-remote`.

- `remote_read_allowed` now lists `ListActivity`, `CountActivity`,
  `ListStorageBreakdown`, `ListLargestMessages`, `ListStaleThreads`,
  `ListContactAsymmetry`, `ListContactDecay`, `ListResponseTime`, `Wrapped`,
  `ListCadenceDrift` and `ListCadenceWatch`. Every paired key holds
  `mail_read`, so these load on the phone.
- `remote_triage_allowed` now lists `RedactActivity`, `PauseActivity`,
  `ResumeActivity`, `RebuildAnalytics`, `WatchCadence`, `UnwatchCadence` and
  `ScanDeliveries`. `mail_triage` already means "change how mail is organised
  and tracked", and these change the host's derived views or the activity
  record. They do not touch credentials, host settings or files. `mail_ai`
  does not fit: none of them call a model.
- Superseded on `t3/mxr-ios-review-server`: `RedactActivity`, `PauseActivity`
  and `ResumeActivity` now need `remote_admin`, not `mail_triage`. They change
  the record of what devices did, so a triage key must not hide its own
  actions. The host always records a remote pause, resume or redaction with
  `remote_client_id`, and a remote redaction never removes `activity.*` rows.
- `ExportActivity` and `PruneActivity` stay host only. Export writes or
  returns the raw log, and prune hard-deletes rows.
- A missing grant now returns `remote_grant_required` (HTTP 403) with the
  missing capability and the host command
  `mxr serve clients grant <client-id> --allow-triage --confirm`. The new
  `grant` command adds a grant to an existing registration.
- The phone shows real data on Activity, Analytics, Wrapped and Cadence, a
  Deliveries scan with a preview, and a permission state with the grant
  command and a "Check again" action when a write needs `mail_triage`.
- Every iPhone screen that writes through these endpoints opens the same
  permission sheet on `remote_grant_required`, also when Undo in a toast
  gets the 403 (for example, watching a contact again after Unwatch in
  Cadence). Rules, Accounts, Settings, Owed, Focus, Promises, Deliveries,
  Activity, Analytics, Subscriptions, Ask, Invites, Recovery and Diagnostics
  share this path. `apps/ios/Tests/PermissionResponseTests.swift` drives the
  real 403 parsing in `MxrAPIClient` through a stubbed `URLProtocol`.

## Two smaller server gaps

**Status:** fixed in e36d62739

- **Activity undo.** `ActivityEntry` now carries `mutation_id` while the undo
  for that action is still live. The phone and the web Activity view show
  Undo on those rows.
- **Promise reopen.** `POST /api/v1/mail/commitments/{id}/reopen` reopens a
  resolved promise and the tasks its resolve closed. The phone's "Mark done"
  swipe and the web "done" actions show an Undo that calls it.

## Server paths checked

- `crates/protocol/src/remote.rs` (`remote_read_allowed`)
- `crates/protocol/src/remote/workflow_policy.rs`
- `crates/daemon/src/handler/remote.rs` (`grant_denial`)
- `crates/web/src/routes_v6.rs`, `crates/web/src/insight_routes.rs`,
  `crates/web/src/lib.rs` (`ScanDeliveriesRequest`)
- `crates/protocol/src/types.rs` (`ActivityEntry`)
