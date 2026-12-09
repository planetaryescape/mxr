# Local bridge multi-user token isolation and upgrade restart

## Summary

Two pre-existing `mxr web` bridge behaviours surfaced during the first-install adversarial review (`4af0edb62`):

1. **Loopback token bootstrap across macOS users**: `GET /api/v1/auth/local-token` serves the bridge bearer token to any loopback TCP caller (`crates/web/src/router.rs`), and `existing_bridge()` in `crates/cli/src/commands/web.rs` adopts a listener on port 42829 based on its unauthenticated `/api/v1/health` reply. On a shared macOS computer with multiple local accounts logged in simultaneously, another local user could request the bearer token or spoof the local listener.
2. **Stale detached bridge after desktop app replacement**: When a user quits `mxr.app`, drags a newer `mxr.app` into Applications, and reopens it, the detached `mxr web` bridge process from the previous version may still be running on port 42829. `existing_bridge()` reuses that older listener and serves its embedded web SPA instead of restarting the bridge from the newly bundled `mxr-engine`.

## Proposed fix

- Record the bridge process build ID and UID alongside its PID/port state, and restart a verified stale bridge owned by the same user when its build ID differs from the current `mxr` binary.
- Issue a short-lived desktop session grant over the owner-only Unix domain socket (or equivalent user-bound handshake) for `mxr.app` so desktop launches do not rely on unauthenticated loopback `local-token` bootstrap.
