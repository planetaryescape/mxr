# mxr-sdk

Rust SDK for [mxr](https://mxr.sh), a mail client whose daemon keeps your mail
on your own machine. Your app talks to the daemon. The daemon syncs, searches
and sends.

## Use it

Install [mxr](https://github.com/planetaryescape/mxr) and start it once, so
that a daemon is running. Then add the SDK:

```bash
cargo add mxr-sdk
cargo add tokio --features macros,rt
```

```rust,no_run
use mxr_sdk::{ops, Mxr};

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), mxr_sdk::Error> {
    let mxr = Mxr::connect().await?;
    let found = mxr
        .call(ops::Search::new("is:inbox is:unread").limit(10))
        .await?;
    let ids = found.results.into_iter().map(|hit| hit.message_id).collect();
    for mail in mxr.call(ops::ListEnvelopesByIds::new(ids)).await? {
        println!("{}  {}", mail.from.email, mail.subject);
    }
    Ok(())
}
```

`Mxr::connect` uses the installed mxr and the daemon that its configuration
selects, in debug and release builds. Set `MXR_INSTANCE` to use another
instance, such as `mxr-dev`, or `MXR_SOCKET_PATH` to use another socket.

## What the session does for you

- It reconnects after a lost connection and bounds each call to 60 seconds.
- It repeats a read that the connection lost. It never repeats a change.
- Interactive clients can opt into parallel safe reads with
  `Mxr::builder().read_concurrency(4).connect().await?` so foreground opens do
  not wait behind background refreshes. The default is `1`. Mutations stay
  strictly ordered on the primary connection, `mxr.events()` never emits
  duplicates from pooled sockets, and `cmd://` stdio transports stay single
  connection.
- `mxr.events()` streams new mail, changed mail, sync progress and the state of
  the connection. Changes that happen while you are offline are not repeated,
  so read your views again after `ConnectionState::Connected`.

The [`inbox` example](https://github.com/planetaryescape/mxr/blob/main/sdks/rust/examples/inbox.rs)
lists, reads, archives, undoes and watches with the public API only.

## Test your app

The `test-util` feature adds `mxr_sdk::testing::daemon()`, a session whose
calls your test answers. No daemon runs.

## Versions

The crate takes the version of the mxr release it ships with. The SDK connects
to any daemon in the same protocol range, so the two versions need not match.
Below 1.0 any release can change the API. Pin an exact version, such as
`mxr-sdk = "=X.Y.Z"`, if you need upgrades to be deliberate.

`mxr-core`, `mxr-protocol`, `mxr-config` and `mxr-transport` are parts of this
crate and have no stable API. Use the types that `mxr-sdk` re-exports.

## Licence

MIT or Apache-2.0, at your option.
