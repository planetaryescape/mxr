# Small faults that the round 19 review found

**Status:** open · **Severity:** polish · **Found:** 2026-12-26 (review of the web app at `f7bbb69bd`)

None of these lose mail or act on the wrong email. They wait for a small pull
request after #1498.

## Letters

- If you type `&#0042;` in Plain text or Vim, the text part of the email shows `*`. That spelling belongs to Rich text (`core/outbound/src/render.rs`). `&#42;` stays as typed.
