# Small faults that the round 18 review found

**Status:** open · **Severity:** polish · **Found:** 2026-12-26 (review of the web app at `f894e68ed`)

None of these lose mail or act on the wrong email. They wait for a small pull
request after #1498.

## Sending

- After a reply, a row in Messages showed its old text for some seconds. Seen once.
