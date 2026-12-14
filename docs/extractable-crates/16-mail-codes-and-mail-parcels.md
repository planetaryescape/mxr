---
candidate: mail-codes, mail-parcels
status: in-repo crates, not published
decision: publish after four weeks of use on real mail in an mxr release
mxr_source: crates/mail-codes, crates/mail-parcels, crates/mail-signs
last_reviewed: 2026-12-14
---

# The code finder and the parcel finder do not need mxr

`crates/mail-codes` finds the sign-in code in an email (D201).
`crates/mail-parcels` finds the parcel: its stage, numbers, courier and arrival
(D202). Both run on the device, keep no state and depend on no mxr crate. Any
Rust project can use them today from this repository. Their READMEs have the
steps: [mail-codes](../../crates/mail-codes/README.md),
[mail-parcels](../../crates/mail-parcels/README.md).

Both use [mail-signs](../../crates/mail-signs/README.md), which splits an email
into lines and values and describes what stands around each value.

| In the crates | In mxr |
|---|---|
| which value is the code, and how sure | how long the code lasts, the sender check, the Copy button |
| whether the email is about a parcel, its stage and its numbers | joining the emails of one order, tracking links, reminders |
| the words that say the arrival day | the date that those words mean, from the day of the email |
| the fitter and the invented emails | the optional model step for emails that the finder turned down |

## The publishing bar: two of three pass

| Test ([lesson 10](../extracted-crates/lessons/10-publishing-bar.md)) | Today | Why |
|---|---|---|
| Real gap | To confirm before publishing | Search crates.io again when the gate opens |
| Non-trivial | Pass | Fitted weights, about 30 languages, held-out emails with a lowest score that may ship |
| Production-credible seed | Not yet | No release has shipped them |

## What is left before they can be published

1. Ship them in an mxr release and run them on real mail for four weeks.
2. Publish `mail-signs` first, because the other two need it.
3. Leave the invented emails out of the packages (`exclude`).
4. Follow the external-repository plan in the
   [lessons](../extracted-crates/lessons/README.md).

## Unresolved questions

1. Do the three crates share one repository? I suggest yes, because a change in
   `mail-signs` needs a new fit in the other two.
