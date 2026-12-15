# New mail reassesses every thread from the sender

Status: fixed in [#1230](https://github.com/planetaryescape/mxr/pull/1230). Measured on 14 December 2026 on a mailbox of 122,310 messages in a 13 GB database.

## What happened

A message insert advances the sender's row in `assessment_sender_inputs`. The view `assessment_effective_thread_inputs` then reported every thread with mail from that sender as changed. The reconciler assessed each of those threads again and wrote its asks assessment again, even when no answer changed.

In the 30 days before the measurement, the sender of an average arriving message had 195 threads in the account. The largest sender had 1,635.

## What it costs

On the running daemon before the fix:

| Event | Threads assessed again | Read through `read` calls |
| --- | ---: | ---: |
| Two messages in one sync | 844 | 3.0 GB in 40 seconds |
| One message | 313 | 3.8 GB in 15 seconds |

## What the daemon does now

Each sender row stores a digest of the facts that the classifier reads, and the revision at which they were seen. Before the reconciler scans dirty threads it recomputes the digest for the unsettled senders and writes the previous revision back when the digest matches, so the view no longer marks every thread from that sender as changed. A sender whose facts changed keeps its new revision, and a sender whose address is spelt in more than one case stays unsettled. [The decision log](../code-decisions/daemon.md) gives the reasoning.

## What it costs on a copy of the mailbox

One message from a sender with 200 threads, on v0.6.316 with the change and with the same code made to settle nothing:

| Work | Before | After |
| --- | ---: | ---: |
| Find the threads to assess | 4.8 MB, 100 threads in the first page | 0.1 MB, 1 thread |
| Assess them | 5.9 GB | 0.47 GB |
| Record the sender's facts | — | 1.2 MB |

The `After` figure for assessment includes the first assessment of the new thread, which the arriving message needs either way.

The first pass after the upgrade records a digest for every sender: 10,179 senders took 1.17 GB of reads over 51 pages of 200. The reconciler takes one page per tick, so the daemon spends about two minutes on it after the restart.

## Other per-message costs that remain

| Work | MB read | Why |
| --- | ---: | --- |
| Plan the Reading list | 192 | `reading::after_sync` places the whole inbox to find items that faded. |
| Relationship profile | 52–123 | `recent_contact_messages` parses the recipients of every message in the account, because no index maps a recipient to messages. |
| Link late replies | 58 | The post-sync repair and the one-minute loop each walk all 7,653 waiting replies. |
| List-Id repair | 6,600 | Once per start, on the first new message. It reads every body. |

## Options not taken

1. Keep the revision of an assessment outside the large row, so that an unchanged answer costs one small write. It still assesses every thread from the sender.
2. Store less in an asks assessment. `facts.zones` and `units` repeat text that the body already holds.

`mail_assessments` holds 6.2 GB, more than the 4.7 GB of message bodies. A row of the asks policy averages 48 KB and the largest is 2.8 MB. In a sample of 300 rows, `facts.zones` took about 37 KB of an average row and `units` about 13 KB. `write_asks` updates the row when the input revision differs, so it writes the whole assessment again although the fingerprint is the same.

## How to measure

Run the post-sync steps against a private copy of the database and read `rchar` from `/proc/self/io` around each step. [The resource guide](../contributing/daemon-resource-use.md) gives the budget and the per-step table. Delete the copy afterwards because it contains mail.
