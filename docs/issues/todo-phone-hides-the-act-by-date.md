# On a phone a to-do's act-by date is not visible

**Status:** open · **Found:** 2026-12-01, [interface craft audit](../research/interface-craft-2026-12-01.md), at `c2240b0a1`

At 390 px the row shows "Sam Okafor …  shows up Tu…". `when_label` is capped at 45% of the line, and its first words are the window, so the date to act by is the part that is cut.

## Smallest fix

Give the phone the act-by part only, or put the date on its own line. The label is one string from the daemon, so the two parts need their own fields.
