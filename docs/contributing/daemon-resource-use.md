# Measure background memory, CPU and reads

Use these steps to check whether a settled daemon stays within its budget. Run them against a release build on Linux. They read counters from `/proc` and do not change the daemon or its mail.

## Compare a settled daemon with this budget

The budget applies to a mailbox of about 120,000 messages after initial sync, over at least one hour, with semantic search off.

| Measure | Budget | v0.6.308 after 17 hours |
| --- | --- | --- |
| `RssAnon` + `VmSwap` | 300 MB | 206 MB |
| `VmHWM` | 512 MB | 213 MB |
| CPU time / elapsed time | 1% of one core | 1.1% |
| Bytes read through `read` calls | 1 MB/s | 5.4 MB/s |
| Threads | 20 | 13–15 |

Add `VmSwap` to `RssAnon`. Resident memory alone looks small on a host that has swapped the daemon out.

The measured daemon had 122,282 messages in a 13 GB database, two Gmail API accounts and one IMAP account. [Issue 1123](https://github.com/planetaryescape/mxr/issues/1123) recorded 6.1 GB of anonymous and swapped memory and 23% of one core on v0.6.241 with 113,343 messages. The two hosts and account types differ, so compare the order of magnitude only.

## Sample the daemon for an hour

`mxr status` names the daemon that answers your client, however it was started.

```sh
pid=$(mxr status --format json | jq .daemon_pid)
for _ in $(seq 61); do
  date +%T
  grep -E 'VmHWM|RssAnon|VmSwap|Threads' "/proc/$pid/status"
  grep -E 'rchar|syscr' "/proc/$pid/io"
  ps -o time= -p "$pid"
  sleep 60
done > daemon-samples.txt
```

Do not open a client during that hour. The counters need different arithmetic:

- CPU time, `rchar` and `syscr` only increase. Subtract the first sample from the last and divide by the elapsed time.
- `RssAnon`, `VmSwap` and `Threads` are values at one moment. Report the mean and the maximum of the samples.
- `VmHWM` is the peak since the daemon started. Compare the last sample with the budget.

`rchar` counts SQLite pages served from the page cache as well as disk reads, so it shows repeated scans that `read_bytes` hides.

## Find a repeated scan

Sample `syscr` each second for two minutes. A background query that repeats without new work reads the same number of pages each time.

```sh
last=0
for _ in $(seq 120); do
  now=$(awk '/syscr/ {print $2}' "/proc/$pid/io")
  [ "$last" -gt 0 ] && [ $((now - last)) -gt 1000 ] && echo "$(date +%T) $((now - last)) reads"
  last=$now
  sleep 1
done
```

Match the time of each burst to the sync entries in the daemon log, or to the loop offsets in [`loops.rs`](../../crates/daemon/src/loops.rs). Then count the reads of the suspected query on a private copy of the database. Put the query in `query.sql`. The cache size matches a daemon reader, and the filter keeps mail out of the output.

```sh
sqlite3 copy.db <<'SQL' | grep 'Page cache misses'
PRAGMA cache_size = -2048;
.stats on
.read query.sql
SQL
```

Each miss is one page read. For the reply query below, this printed 14,284 against bursts of 14,288. Delete the copy when you finish because it contains mail.

## Check for a stalled disk

A daemon can wait minutes for one small write when the disk is stalled. The log shows `slow statement` for a single-row insert and `pool timed out while waiting for an open connection`. SQLite waits 30 seconds at most for a lock, so a longer insert points to the disk.

```sh
cat /proc/pressure/io
grep -H . /sys/fs/btrfs/*/commit_stats
systemctl list-units --state=activating
```

A high `full avg10` means that most work on the host waits for the disk. The second command needs btrfs and Linux 6.0 or later. `max_commit_ms` is the longest finished commit since the filesystem was mounted. Compare it with the longest insert in the log after the stall ends. During a stall, read `cur_commit_ms` where the file has it. The last command lists running one-shot jobs, such as a trim or a backup.

On 14 December 2026 one insert took 461.1 seconds and `max_commit_ms` was 461,492. A weekly `fstrim` had run for four hours on a QLC drive. The stalls ended in the second that it stopped. A minimum extent of 16 MB brought the next trim down to 10 seconds.

## What v0.6.308 repeated

Three queries account for the reads. The table shows pages of 4 KiB per run on the mailbox above.

| Work | When it ran | Before | After |
| --- | --- | ---: | ---: |
| Delete UIDs that the IMAP server no longer has | Each IMAP sync | 31,387 | 164–318 |
| Link replies to parents that arrived late | Every minute | 14,288 | 0 until a commit lands |
| Recount labels on the 112,000-message account | After a message write in any account | 286,120 | 6,095 |

The first and last held SQLite's only writer while they ran. The "before" values for the first two come from the running daemon. The others come from the same database copied and read by the store code. The [decision log](../code-decisions/README.md) gives the reason for each change.

## What one new message costs

The steps that follow a sync were run on a copy of the mailbox above, with one new message in the 112,000-message account. The table shows MB read through `read` calls.

| Work | v0.6.312 | After |
| --- | ---: | ---: |
| Find the threads to assess again | 579 | 0.1 |
| Repair analytics data | 186 | 60 |
| Plan the Reading list for the whole inbox | 192 | 192 |
| Rebuild the relationship profile of the sender | 52–123 | 52–123 |
| Recount labels | 25 | 25 |
| Other steps | 15 | 15 |

A new message used to make the daemon assess every thread from the same sender again. On the copy, 206 threads cost 190 MB. On the running daemon, 313 threads from one sender cost about 3 GB, because each assessment was rewritten and some are several megabytes. The daemon now records a digest of the sender facts that the classifier reads and settles the sender before it scans dirty threads, so a message from a sender whose facts did not change assesses only its own thread. On a copy of this mailbox, one message from a sender with 200 threads fell from 5.9 GB to 0.47 GB of assessment reads, and the scan that finds those threads fell from 4.8 MB to 0.1 MB. [The issue](../issues/new-mail-reassesses-every-thread-from-the-sender.md) records the measurements and the one-time cost of recording every sender's facts.

The first new message after a start also runs the List-Id repair. It reads every stored body, 6.6 GB on this mailbox.
