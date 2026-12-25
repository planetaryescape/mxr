# mxr-core

Internal provider-agnostic types, IDs, and provider traits for mxr.

crates.io carries `mxr-core` only because
[`mxr-sdk`](https://crates.io/crates/mxr-sdk) depends on it. It has no
stable API. To build an app on mxr, use `mxr-sdk`. Use `mxr-core` directly
inside the mxr workspace when you are adding or changing provider adapters.

## What It Contains

- typed ids
- account, message, label, draft, and sync types
- provider traits for sync and send adapters
- shared error types

## Build an Adapter

Implement the provider traits from this crate:

- `MailSyncProvider` for inbox sync, read, and mutation support
- `MailSendProvider` for outbound mail

```rust
use mxr_core::{MailSendProvider, MailSyncProvider};
```

Keep provider-specific protocol behavior inside the provider crate. The
daemon should talk to the adapter through these traits.

`mxr-core` does not implement Gmail, IMAP, SMTP, SQLite, search, or
daemon IPC behavior.

## Verification

From the repository root, run the core tests and provider checks.
These commands need no provider credentials. The last command selects
only tests whose names match `provider_offline_smoke_`.

```bash
scripts/cargo-test -p mxr-core --tests
scripts/cargo-test -p mxr-provider-fake --tests
cargo test -p mxr-provider-gmail -p mxr-provider-imap -p mxr-provider-smtp \
  --test live_smoke provider_offline_smoke_
```

Main repository: <https://github.com/planetaryescape/mxr>
