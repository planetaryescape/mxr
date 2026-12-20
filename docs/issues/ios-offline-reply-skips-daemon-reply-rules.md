# Offline replies on iPhone can suggest From instead of Reply-To

**Open for the offline preview.** Found on 20 December 2026 while checking PR #1302 against `crates/daemon/src/handler/reply_recipients.rs`. The send check and the fallback for messages you sent are covered by PR #1350.

## What happens

`MxrMessageRow` lacks Reply-To. When the server cannot start a compose
session, `ReplyAddressing` in `apps/ios/Sources/MXFeatures/Mail/ComposeModel.swift`
uses From for a message from someone else. A list or support desk can ask
for replies at a different address. The writer sees that address only after
reconnecting.

Before sending or uploading a file, `ComposeModel.startServerDraft` compares
To and Cc with the server's list. If they differ, the writer chooses a list
and taps Send again or retries the upload. Bcc stays unchanged.
`differentReplyToRequiresAChoiceBeforeCheckingOrSending` covers both choices
in `apps/ios/Tests/HeldSendDeliveryTests.swift`.

When all To addresses on a message you sent are yours, the phone now tries
Cc, then the original To list, then From. See
`replyToMyOwnMessageFallsBackToCcThenOriginalToThenFrom` in
`apps/ios/Tests/SampleAndReplyTests.swift`.

## How to check

1. Cache a thread whose last message has `Reply-To: desk@example.com` and
   `From: agent@example.com`.
2. Make the compose session request fail, for example by turning off the network.
3. Tap Reply. To shows `agent@example.com`. The offline preview should
   show `desk@example.com`.
4. In a test mailbox, reconnect and tap Send. Check that the server list
   shows `desk@example.com`. Choosing a list must leave the draft unsent.

## Fix options

- Add `reply_to` to the thread message payload and to `MxrMessageRow`, then
  follow the daemon's order in `ReplyAddressing`, with tests that match
  `reply_recipients`' cases.
- Or have the thread response carry each message's reply recipients from the
  daemon, and use those offline instead of computing them on the phone.
