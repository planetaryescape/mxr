# Some IMAP commands do not check the server's final answer

Status: logged, not fixed. No known occurrence.

## What

`async-imap` reads the lines of some answers and stops at the final line
without looking at it. mxr calls these commands that way in
`core/provider-imap/src/session.rs`:

| Command | `NO` or `BAD` | Connection closed early |
|---|---|---|
| `LIST` | taken for success | taken for success |
| `CAPABILITY` | taken for success | taken for success |
| `ENABLE` | taken for success | taken for success |
| `SELECT`, `SELECT` with `QRESYNC`, `STATUS` | an error | taken for success |

None of them changes mail. `LIST` matters most: a connection that closes in
the middle gives a short folder list. `CAPABILITY` can make the server look as
if it had no `MOVE` or `UIDPLUS`.

`UID FETCH`, `UID SEARCH`, `UID STORE`, `UID EXPUNGE`, `EXPUNGE`, `UID COPY`,
`UID MOVE`, `APPEND`, `CREATE`, `RENAME` and `DELETE` are checked. `NAMESPACE`
and `IDLE` were not looked at.

## Fix

Read `LIST` the way `uid_search` reads its answer: run the command, collect
the lines, and require a final `OK`. Then do the same for the others. The test
`a_change_the_server_did_not_confirm_is_an_error` has a server that can give
each wrong answer.
