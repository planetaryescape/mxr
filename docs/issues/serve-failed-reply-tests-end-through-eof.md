# The serve failed-reply tests end through the EOF path

**Status:** open · **Found:** review of #1101 · **Severity:** important

## What happens

`a_failed_setup_reply_closes_an_idle_connection` and
`a_failed_setup_reply_cancels_an_in_flight_read` in `crates/daemon/src/serve.rs` use
`send_then_close`. It drops the client after it sends the request. The connection then ends
through the daemon's EOF handling, not through the failed-reply path that the tests name.

The idle test passes even if the failed-reply handling breaks. The in-flight test still sees
`cancelled == 1`, because EOF also cancels an in-flight read.

The tests used a read-side shutdown before. On macOS, the daemon's reply then succeeds and
is discarded, so that is not portable either.

## Smallest fix

Find another way to make the reply fail on both Linux and macOS, or assert on the failed
send itself, so each test covers only the failed-reply path.
