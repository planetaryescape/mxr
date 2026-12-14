# New mail reassesses every thread from the sender

Status: open. Measured on 14 December 2026 on v0.6.311, with a mailbox of 122,310 messages in a 13 GB database.

## What happens

A message insert advances the sender's row in `assessment_sender_inputs`. The view `assessment_effective_thread_inputs` then reports every thread with mail from that sender as changed. The reconciler assesses each of those threads again and writes its asks assessment again, even when no answer changes.

In the 30 days before the measurement, the sender of an average arriving message had 195 threads in the account. The largest sender had 1,635.

## What it costs

| Event on the running daemon | Threads assessed again | Read through `read` calls |
| --- | ---: | ---: |
| Two messages in one sync | 844 | 3.0 GB in 40 seconds |
| One message | 313 | 3.8 GB in 15 seconds |

About 0.6 GB of each figure was the dirty-thread scan, measured on a copy of the database. The sender-driven scan in the [decision log](../code-decisions/daemon.md) removes it. The rest is the reassessment.

`mail_assessments` holds 6.2 GB, more than the 4.7 GB of message bodies. A row of the asks policy averages 48 KB and the largest is 2.8 MB. In a sample of 300 rows, `facts.zones` took about 37 KB of an average row and `units` about 13 KB. `write_asks` updates the row when the input revision differs, so it writes the whole assessment again although the fingerprint is the same. The to-do projection then reads the stored assessment.

## Other per-message costs that remain

| Work | MB read | Why |
| --- | ---: | --- |
| Plan the Reading list | 192 | `reading::after_sync` places the whole inbox to find items that faded. |
| Relationship profile | 52–123 | `recent_contact_messages` parses the recipients of every message in the account, because no index maps a recipient to messages. |
| Link late replies | 58 | The post-sync repair and the one-minute loop each walk all 7,653 waiting replies. |
| List-Id repair | 6,600 | Once per start, on the first new message. It reads every body. |

## Options

1. Advance the sender revision only when the sender facts that the classifier reads have changed: `wrote_to`, `templated`, `written_to` and the screener decision. A new message from a known sender rarely changes them. This needs a stored digest for each sender and a change to the triggers or the reconciler.
2. Keep the revision of an assessment outside the large row, so that an unchanged answer costs one small write.
3. Store less in an asks assessment. `facts.zones` and `units` repeat text that the body already holds.

## How to measure

Run the post-sync steps against a private copy of the database and read `rchar` from `/proc/self/io` around each step. [The resource guide](../contributing/daemon-resource-use.md) gives the budget and the per-step table. Delete the copy afterwards because it contains mail.
