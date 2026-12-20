# The iPhone's offline reply skips Reply-To and the daemon's fallbacks

**Status:** open · **Found:** closeout check of PR #1302 against `crates/daemon/src/handler/reply_recipients.rs`, 20 December 2026 · **Severity:** should-fix

## What happens

When the server cannot start a compose session, `ComposeModel.addressFromThread`
fills Reply, Reply all and Forward from the cached thread. It uses
`ReplyAddressing` in `apps/ios/Sources/MXFeatures/Mail/ComposeModel.swift`.
That is a second copy of the daemon's `reply_recipients`, and the two differ:

| Case | Daemon (`reply_recipients`) | iPhone fallback (`ReplyAddressing`) |
|---|---|---|
| The message has a Reply-To header | Replies go to Reply-To | Replies go to From. `MxrMessageRow` has no Reply-To field. |
| I sent it, and every To address is mine | To falls back to Cc, then the original To, then From | To is empty |

Online replies are not affected. They start a compose session on the server
(`startComposeSession`), and the daemon fills recipients with
`reply_recipients` (`crates/daemon/src/handler/mutations.rs`). Sample mode
always uses the phone's fallback.

## Why it matters

A reply written offline to a list or a support desk can go to the wrong person.
A reply to a note you sent yourself opens with no recipient.

## How to check

1. Cache a thread whose last message has `Reply-To: desk@example.com` and
   `From: agent@example.com`.
2. Make the compose session request fail, for example by turning off the network.
3. Tap Reply. To shows `agent@example.com`. The daemon would use
   `desk@example.com`.

## Fix options

- Add `reply_to` to the thread message payload and to `MxrMessageRow`, then
  follow the daemon's order in `ReplyAddressing`, with tests that match
  `reply_recipients`' cases.
- Or have the thread response carry each message's reply recipients from the
  daemon, and use those offline instead of computing them on the phone.
