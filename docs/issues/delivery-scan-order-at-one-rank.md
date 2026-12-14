# Two older emails in the wrong order can set an old delivery stage or day

**Status:** open · **Severity:** low · **Found:** 2026-12-14 (parcel finder, D202)

A delivery keeps the time of its latest email, `last_event_at`. It does not keep
the time of the email that gave its stage, or the time of the one that gave its
arrival day. Thus three emails can give an old result when the scan reads them
in the wrong order:

- **Stage.** Out for delivery (day 1), attempted (day 2), in transit (day 3). If
  the scan reads day 1, day 3 and then day 2, the delivery stays "out for
  delivery".
- **Day.** The same occurs when the last email read is neither the first nor the
  latest one that states a day.

A sync and `scan_recent` both read the oldest email first, so this needs mail
that arrives late. The next email about the parcel corrects it.

A correction needs the time of each email in `delivery_messages` next to its
stage, or two new columns in `deliveries`. Start in `merge_into` in
`crates/deliveries/src/lifecycle.rs`.
