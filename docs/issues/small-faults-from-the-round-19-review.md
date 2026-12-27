# Small faults that the round 19 review found

**Status:** open · **Severity:** polish · **Found:** 2026-12-26 (review of the web app at `f7bbb69bd`)

None of these lose mail or act on the wrong email. They wait for a small pull
request after #1498.

## To-dos

- `t` pressed twice within 50 ms on Notices makes two equal to-dos. `t` in a second window makes one more. The second press must say that it is already in Todos (`core/daemon/src/handler/todos.rs`, `features/updates/updatesVerbs.ts`).

## Letters

- In Plain text, the lines after a line such as `Dear <First Last>` start with two extra spaces. The email has them too.
- In Rich text, a paragraph can lose all its bold and italic when one piece of it cannot be written, for example bold text that ends in `!` directly before a letter.
- If you type `&#0042;` in Plain text or Vim, the text part of the email shows `*`. That spelling belongs to Rich text (`core/outbound/src/render.rs`). `&#42;` stays as typed.
- In Rich text, a bold web address directly before `-` or `—` shows `**` and gets a wrong link.

## Sending and Undo

- When mxr takes more than 2 s to answer, nothing shows after `u` until the answer comes. A second `u` then says "Nothing to undo".
- When the last save takes longer than about 1 s and the letter is closed after Send, nothing shows until the countdown starts. mxr could say "Saving…" at once.
- mxr stops during the countdown. `r` on the same email then opens an empty letter and does not say that a reply already waits.
- Drafts can keep the row of a send that another window cancelled. "Cancel send" then fails, and the row stays (`features/drafts/ScheduledSends.tsx`). Seen once.
- A late answer can take `u` back from a send. Press `s`, then `r` on an email that counts down. If the answer to `s` comes after `r`, its message covers the countdown and `u` undoes the star (`state/undoStore.ts`). It needs an answer that takes about 1 s.

## Accessibility

- The loading list of All Mail has the role `status` on a `ul`, which axe reports (`aria-allowed-role`).
