# People on Now go away for a moment during the first sync

**Status:** open · **Severity:** low · **Found:** 2026-12-25 (review of the web app)

While mxr reads a mailbox for the first time, people who are already on Now can
go away and come back in less than a second.

The test used the fake mailbox with 20,000 messages and pages of 500. Now had
5 conversations. When the stored count went from 500 to 1,000, one answer from
`GET /api/v1/mail/now` had 1 conversation. The next answer, 0.9 seconds later,
had 5 again. The page showed an empty list for 0.4 seconds.

After the first sync this does not occur.

The cause is not known. The drop occurs just after a page of mail is stored,
so the likely place is the step that sorts new mail again. Start with
`core/daemon/src/handler/now.rs`, `core/daemon/src/handler/desk.rs` and
`core/store/src/desk.rs`.
