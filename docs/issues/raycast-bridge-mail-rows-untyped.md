# Raycast hand-types the mailbox, search and thread rows

**Status:** fixed · **Severity:** low · **Found:** 2026-11-22 (delete-comment sweep, slice d-apps)

`apps/raycast/src/bridge/mail.ts` previously declared the row JSON that the mailbox,
search and thread bridge routes return, because the OpenAPI spec did not
describe those rows. Those types mirrored the web app's `features/mailbox/types.ts`,
so a bridge change could break Raycast without a type error.

The bridge now publishes the mailbox, search and thread response schemas.
Raycast takes its row, label, message body and thread types from the generated contract.
