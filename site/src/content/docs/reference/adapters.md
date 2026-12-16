---
title: Adapters
description: Provider model, current adapter surface, and what each adapter is responsible for.
---

mxr keeps provider-specific logic in adapters. The rest of the app works against one internal model.

## Current adapter surface

| Adapter | Sync | Send | Labels / folders | Mutations | Notes |
|---|---|---|---|---|---|
| Gmail | yes | yes | labels | yes | direct Gmail adapter; automatic draft sync and `is:answered` parity from sent replies |
| IMAP | yes | no | folders (Gmail: `X-GM-LABELS`) | yes | usually paired with SMTP; mutates Gmail labels in place when `X-GM-EXT-1` and All Mail are exposed; automatic `\Drafts` sync when the server exposes or allows it, optional `archive_folder`/`trash_folder` overrides, explicit `tls_mode` (`implicit`/`starttls`/`none`), custom IMAP keywords, `UTF8=ACCEPT`, and move-invariant `MessageId` when `X-GM-MSGID` or a valid `Message-ID` is present (otherwise `mailbox:uid`) |
| SMTP | no | yes | no | no | send-only adapter; supports explicit `tls_mode`, `tls_cert_sha256` pinning, and `SMTPUTF8` |
| JMAP | yes | yes | mailboxes and keywords | yes | RFC 8620 and RFC 8621 adapter (`crates/provider-jmap`); `/.well-known/jmap` discovery, `cannotCalculateChanges` recovery, and `EmailSubmission/set` |
| POP3 | yes | no | INBOX only | delete | RFC 1939 and RFC 2595 adapter (`crates/provider-pop3`), paired with SMTP for send; `UIDL` leave-on-server sync, `DELE` committed on `QUIT`, implicit TLS, `STLS`, and `tls_cert_sha256` pinning |
| Outlook Personal | yes | yes | folders/categories | yes | Microsoft consumer accounts (IMAP + SMTP over XOAUTH2) |
| Outlook Work | yes | yes | folders/categories | yes | Microsoft 365 work/school accounts (IMAP + SMTP over XOAUTH2) |
| Fake | yes | yes | fixture labels | yes | tests and local development |

## Why this boundary matters

- Store and search do not need provider-specific code.
- The daemon can swap providers without being rewritten.
- New adapters have one contract to satisfy instead of a pile of hidden assumptions.

## Contract

The daemon talks to providers through `MailSyncProvider` and `MailSendProvider`.
Mailbox draft operations (`supports_mailbox_drafts`,
`resolve_mailbox_reply_thread_id`, `save_mailbox_draft`,
`update_mailbox_draft`, `fetch_mailbox_draft_revision`, `fetch_mailbox_draft`,
`delete_mailbox_draft`, `has_sent_message_id`) live on `MailSyncProvider` so
draft sync works on sync-only and draft-only accounts without send permission.

That means:

- core defines the traits
- adapters depend on core
- daemon uses the traits, not provider-specific client types

Provider weirdness stops here. Above this layer, the daemon and IPC should speak internal mail/runtime concepts, not Gmail- or IMAP-specific payloads.

## Conformance

Adapter trait compliance is verified in two layers:

- `mxr-provider-fake` exports internal conformance helpers and canonical fixtures so adapter authors can test trait behavior before plugging a provider into the daemon.
- [`mail-conformance`](/reference/conformance/) runs 101 black-box, RFC 2119-traced tests against the real `mxr` binary over loopback IMAP, SMTP, TLS, HTTP/HTTPS, POP3, and JMAP servers.

## Writing a new adapter

1. Create a crate that depends only on `mxr-core`.
2. Implement one or both provider traits.
3. Map provider state into the mxr internal model.
4. Run the conformance and fixture tests.

For the detailed contract, see:

- [Conformance tests](/reference/conformance/)
- [Adapter development](/guides/adapter-development/)
- [Blueprint provider design](https://github.com/planetaryescape/mxr/blob/main/docs/blueprint/03-providers.md)
