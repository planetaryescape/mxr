---
candidate: mail-codes, mail-parcels, mail-signs
status: published
last_reviewed: 2026-12-15
---

# The code finder and the parcel finder do not need mxr

`mail-codes` finds the sign-in code in an email (D201).
`mail-parcels` finds the parcel: its stage, numbers, courier and arrival
(D202). Both run on the device, keep no state and depend on no mxr crate. Their READMEs have the
steps: [mail-codes](https://github.com/planetaryescape/mail-codes/blob/main/README.md),
[mail-parcels](https://github.com/planetaryescape/mail-parcels/blob/main/README.md).

Both use [mail-signs](https://github.com/planetaryescape/mail-signs/blob/main/README.md), which splits an email
into lines and values and describes what stands around each value.

| In the crates | In mxr |
|---|---|
| which value is the code, and how sure | how long the code lasts, the sender check, the Copy button |
| whether the email is about a parcel, its stage and its numbers | joining the emails of one order, tracking links, reminders |
| the words that say the arrival day | the date that those words mean, from the day of the email |
| the fitter and the invented emails | the optional model step for emails that the finder turned down |

## mxr uses version 0.1.0 from crates.io

- [mail-codes on crates.io](https://crates.io/crates/mail-codes/0.1.0) and [its repository](https://github.com/planetaryescape/mail-codes)
- [mail-parcels on crates.io](https://crates.io/crates/mail-parcels/0.1.0) and [its repository](https://github.com/planetaryescape/mail-parcels)
- [mail-signs on crates.io](https://crates.io/crates/mail-signs/0.1.0) and [its repository](https://github.com/planetaryescape/mail-signs)

Publish changes to `mail-signs` first. Both finders use the published library.

## Original assessment before publication

[The original assessment](https://github.com/planetaryescape/mxr/blob/bc5f3fac4aa762f6741464a45aebb151d881e301/docs/extractable-crates/16-mail-codes-and-mail-parcels.md) records the proposed four-week trial and release criteria. The first publication preceded that trial.
