# To do misses work finished outside mxr

Status: open. Observed on 30 November 2026 with mxr 0.6.251.

The live `mxr todo list --format json` response included an answered
invite, a completed verification, and four bills the user said were stale.
Sync recorded the invite and verification emails leaving the inbox. The stored
invite still said `NEEDS-ACTION`. The verification had no later incoming
email from the same sender or thread. The four bills had no resolution offers.

At `origin/main` commit `c2240b0a106152b21dc3be053afd40e1a27bcaec`,
[the task sweep](https://github.com/planetaryescape/mxr/blob/c2240b0a106152b21dc3be053afd40e1a27bcaec/crates/store/src/todos.rs#L1133-L1185) checks stored attendee
status and keeps bills open past their relevance window.
[Provider filing](../reference/mode-filing.md) records when mail leaves the
inbox. [D117](../blueprint/15-decision-log.md#d117-the-open-modes-questions-are-decided-so-building-can-start)
keeps bills open until the user acts.

## Check calendar status when Sent has no reply

The fix reads the account's attendee status and finds matching calendar
replies in Sent. Raycast can also review an email that offers completion.
Test a reply made in Google Calendar without a copy in Sent. Reading the
event directly requires Google Calendar access. If mxr adds that access,
check that the event and attendee match before closing the task.

For verification and payment, look for confirmation that names the exact
account or bill. Use the existing review flow when a later email provides that
evidence. Keep the task open if the only signals are inbox filing, age, or
another bill from the same sender.
