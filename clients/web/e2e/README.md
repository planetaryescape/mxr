# Web E2E suite (Playwright)

These specs run the web app against a real `mxr` daemon (the fake provider's demo mailbox, started by `scripts/e2e-server.mjs`) with SQLite storage. Each test is the one journey that guards a core capability end to end: browser → bridge → daemon → store and back, or a daemon or sync event reaching the page.

## The journeys

[The journey registry](journeys.json) selects the main suite. Extend the existing journey for a capability. Add one only when it exercises a new core workflow or a browser-only contract.

The performance gate runs separately with `npm run e2e:perf`.

## Running it

Install the [Rust and Linux prerequisites](../../../CONTRIBUTING.md) first.
Build the daemon with `cargo build --locked -p mxr` from the repository
root. In `clients/web`, run `npm ci` and `npx playwright install --with-deps chromium`
before the first run. The fake mailbox needs no credentials.

Use a disposable directory for `MXR_E2E_RUNTIME_DIR`. The
[test server](../scripts/e2e-server.mjs) deletes and recreates it at startup.

Run `npm run e2e` or `npm run e2e:engine` for the Chromium suite. CI runs
that suite on relevant changes in pull requests and on `main`. To check
WebKit locally, run `npx playwright install webkit` and `npm run e2e:webkit`.

Each run starts its own daemon on `MXR_E2E_BRIDGE_PORT` (default 17777, control port one above) and Vite on `MXR_E2E_APP_PORT` (default 5173), with its state in `MXR_E2E_RUNTIME_DIR`. Give a second checkout its own ports and directory. `scripts/e2e-server.mjs` refuses to start when the bridge or control port is taken, because a daemon that can't bind its bridge keeps running without it and the suite would otherwise run against the other daemon. `MXR_E2E_BIN` points at the `mxr` binary to run (default `target-cli/debug/mxr`).

Every spec shares one daemon and one mailbox, on one worker, so a test that changes shared state should leave it as it found it: undo the change, or archive the mail it delivered.
