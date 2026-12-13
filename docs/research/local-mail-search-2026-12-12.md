# Local mail search on 200,000 messages

Run the [benchmark](../../scripts/benchmark-mail-search.py) with Python 3.11 or newer, mxr and Notmuch on your PATH. Pass the database from a completed synthetic mxr demo. The script checks for the demo marker and fake providers. It builds separate temporary indexes on disk under the current directory.

```sh
python3 scripts/benchmark-mail-search.py /path/to/mxr-demo/mxr.db --runs 31 > results.json
```

To create the input, run these commands in a new shell from a directory with several GB of free space. The 200,000-message demo can take over an hour to seed. The benchmark excludes that time.

```sh
profile=$(mktemp -d "$PWD/mail-demo.XXXXXXXX")
export HOME="$profile" XDG_DATA_HOME="$profile/data" XDG_CONFIG_HOME="$profile/config"
export XDG_RUNTIME_DIR="$profile" XDG_CACHE_HOME="$profile/cache"
export MXR_SOCKET_PATH="$profile/m.sock" MXR_KEYCHAIN=off MXR_ACTIVITY=off
unset MXR_INSTANCE MXR_CONFIG_DIR MXR_DATA_DIR MXR_DAEMON_ADDR
mxr demo --messages 200000 --no-tui
mxr demo stop
python3 scripts/benchmark-mail-search.py "$profile/data/mxr-demo/mxr.db" > results.json
```

## Linux release 0.6.305

We checked the [Linux archive from the release build](https://github.com/planetaryescape/mxr/actions/runs/48957265172) for `v0.6.305` at `17ea73836` and ran `bin/mxr` with its sibling `mxr-runtime`. The archive's SHA-256 was `3e07a9437c3cbbb020cd045c6892921869930a730b354e0cdec856a6ab0f436b`. Both tools indexed all 200,000 synthetic messages on an AMD Ryzen 5 3600. In this run, `notmuch new` took 94.09 seconds. Starting the mxr daemon with a populated store and an empty search index took 29.91 seconds through the first successful count. We measured one rebuild per tool, with Notmuch first. These timings exclude mail sync and preparation of both inputs.

```sh
python3 scripts/benchmark-mail-search.py /path/to/mxr-demo/mxr.db --interleave --runs 155
```

The two rounds rotated the starting query and tool. Every run returned the same set of up to 50 newest message IDs for each query. Each cell shows the median and p95 in milliseconds across 310 samples per tool per query. Both rounds also favoured mxr on both measures for each query.

| Query | mxr 0.6.305 | Notmuch 0.40 |
|---|---:|---:|
| Failed GitHub builds | 3.96 / 4.85 | 5.90 / 7.00 |
| Sender | 5.16 / 6.06 | 16.58 / 18.42 |
| Subject | 5.08 / 6.00 | 11.23 / 12.74 |
| Sender and subject | 5.21 / 6.32 | 9.91 / 11.42 |
| No matches | 3.71 / 4.33 | 5.75 / 6.78 |

We timed the homepage command separately on a fresh index built from the same store. After two warm-ups, we started a new CLI process and captured stdout and stderr on each run. Across 155 runs, the two results stayed the same. Reading the JSON took 6.45 ms at the median and 12.13 ms at p95, including process startup. The [samples](local-mail-search-2026-12-12-v0.6.305.json) keep the JSON timings separate from the ID comparison.

```sh
mxr search 'from:notifications@github.com subject:failed' --format json
```

## Rebuilding got faster in both orders

We compared the packaged Linux CLI on `perf/full-cli-search` at `4d56d2166` with `perf/index-latency` at `cbec1a193`. We used the release features below for both builds. The [raw measurements](local-mail-search-2026-12-12-rebuild.json) include a separate baseline run, both build orders and the older index.

| Time until all 200,000 messages were searchable | Previous mxr | Updated mxr |
|---|---:|---:|
| Previous build first | 56.94 s | 30.43 s |
| Updated build first | 62.07 s | 28.39 s |

We started each daemon with a fresh copy of the same synthetic SQLite database and no search index. We built the Notmuch index once in 88.57 seconds and reused it across these four runs. The release build was still compiling during the first control run. The second pair ran after compilation finished. Background jobs stayed enabled. An independent baseline run took 98.26 seconds for the previous mxr and 125.36 seconds for Notmuch. Machine load varied. Use the two pairs to compare mxr builds.

After clearing the index, mxr tracks the highest message ID it has written. A higher ID cannot already exist, so mxr can add it without issuing a delete. Equal and lower IDs still use the replacement path. Releasing the writer resets that tracking. The daemon now reads one batch ahead while the index writes the current batch. That can keep two batches in memory. Each batch records its sequence before the read so a live edit or delete can supersede it.

## Date-sorted searches collect the count and the page in one pass

The updated build beat Notmuch on every median and p95 in all four fresh-index rounds. Each cell shows the median / p95 in milliseconds across 620 samples per tool per query (two fresh indexes × two rounds × 155 runs). These runs include starting the CLI and reading its ID output. Each tool returned the same IDs on every run. Relevance ranking still uses a separate count.

| Query | Updated mxr | Notmuch |
|---|---:|---:|
| Failed GitHub builds | 4.01 / 5.04 | 6.05 / 7.04 |
| Sender | 5.15 / 6.40 | 16.83 / 18.92 |
| Subject | 5.08 / 6.16 | 11.35 / 12.91 |
| Sender and subject | 5.21 / 6.26 | 10.01 / 11.31 |
| No matches | 3.78 / 4.57 | 5.87 / 6.99 |

On the older indexes, the updated build also won all five medians and p95s in both 155-run rounds. The previous build won every p95 comparison with Notmuch in this session too. For example, after compilation finished, the previous build returned failed builds at 4.77 ms p95 and the updated one at 4.66 ms across two rounds each. The tests show a repeatable rebuild gain. They cannot establish that the query change alone fixed the earlier latency spikes.

## The first packaged CLI won both fresh-index search rounds

The goal was to beat Notmuch at the median and 95th percentile on all five queries with the regular `mxr search` command. Every run had to return the same message IDs. The [full results](local-mail-search-2026-12-12-full.json) include the individual samples and earlier trials.

We tested the Linux release features on `perf/full-cli-search` at `14daa4779`, based on `origin/main` at `366c98b3f`. The package reports 0.6.304. The published 0.6.304 release predates these changes. The machine had an AMD Ryzen 5 3600 and ran Notmuch 0.40.

After building both indexes from scratch, we ran two rounds on those indexes. Each round rotated the starting query and tool, warmed each query twice per tool and timed 155 runs per query per tool. Each tool went first 75 to 80 times per query in each round. Each cell shows median / p95 in milliseconds, including process startup and reading stdout. The daemon stayed running. We compared up to 50 newest IDs across the full exported message set. The export puts all messages in one Maildir and does not preserve folder placement.

| Query | mxr run 1 | Notmuch run 1 | mxr run 2 | Notmuch run 2 |
|---|---:|---:|---:|---:|
| Failed GitHub builds | 7.21 / 12.85 | 10.24 / 13.64 | 7.31 / 12.21 | 10.05 / 15.76 |
| Sender | 9.44 / 14.39 | 26.21 / 31.52 | 9.38 / 19.51 | 26.25 / 35.53 |
| Subject | 9.27 / 16.91 | 18.12 / 21.56 | 9.03 / 15.64 | 18.20 / 26.83 |
| Sender and subject | 9.92 / 17.30 | 16.29 / 19.85 | 9.08 / 15.49 | 16.05 / 23.25 |
| No matches | 6.27 / 10.00 | 9.12 / 12.68 | 6.16 / 11.09 | 9.14 / 13.34 |

Indexing took 141.29 seconds for mxr and 110.86 seconds for Notmuch. Other builds ran on the machine during testing. On an earlier pair of indexes, mxr won all five medians in two 155-run rounds but lost several p95 comparisons. In one shorter 31-run trial, Notmuch also won the failed-build median. The results measure these queries on this machine with a running daemon. They do not cover cold starts, JSON output or macOS.

To reproduce the Linux package layout from the repository root, keep both executables together. Use a fresh shell for the isolated demo instructions above.

```sh
npm --prefix apps/web ci
npm --prefix apps/web run build
cargo build --locked --release -p mxr --bins --features semantic-local,web-ui,split-runtime
export PATH="$PWD/target-cli/release:$PATH"
python3 scripts/benchmark-mail-search.py /path/to/mxr-demo/mxr.db --interleave --runs 155
```

The Linux installer puts `mxr` and `mxr-runtime` in the same directory. The public command handles search and count directly when it can verify a running local daemon. It delegates other commands, remote connections and daemon startup to the runtime. The standalone build includes the runtime in one executable. The table measures the two-file installation.

## Process startup accounted for most of the earlier CLI latency

In the [first optimization experiment](local-mail-search-2026-12-12-optimized.json) at `34e418982` and its [repeat](local-mail-search-2026-12-12-repeat.json), the full CLI won only the sender median. A separate experimental client won all five medians. Running `--version` alone took a median of 10.43 ms in the full CLI and 2.24 ms in the experiment. We removed the experimental command.

The CLI now reuses the connection it verified. ID output skips a second request for message details. The daemon checks which IDs still exist in visible accounts without loading complete messages. It asks the index for 51 hits for a first page of 50, then reads more if stale hits leave a gap.

The rebuild reads SQLite in pages of 500 messages. It commits after 5,000 messages or when a page brings the batch to at least 8 MiB of body text, HTML and raw headers. It also commits the last partial batch. The earlier default-feature build took 45.42 seconds against 114.54 seconds for Notmuch. Each build had a single timing. The difference between runs warrants a separate indexing test under controlled load.

## The installed CLI lost all five searches before the changes

The test ran on Linux with an AMD Ryzen 5 3600, mxr 0.6.303 and Notmuch 0.40. The demo data came from mxr 0.6.302. Each cell shows the median and 95th percentile in milliseconds. The [raw samples](local-mail-search-2026-12-12.json) include every timed run.

| Query | IDs returned | mxr median / p95 | Notmuch median / p95 |
|---|---:|---:|---:|
| Failed GitHub builds | 2 | 14.99 / 16.09 | 6.25 / 7.18 |
| Sender | 50 | 27.16 / 36.94 | 17.42 / 18.78 |
| Subject | 50 | 28.70 / 31.88 | 11.24 / 13.12 |
| Sender and subject | 50 | 26.70 / 35.93 | 10.02 / 11.64 |
| No matches | 0 | 14.08 / 15.62 | 6.01 / 7.26 |

Each query ran twice to warm the indexes, then 31 times per tool in alternating order. Timing includes launching a CLI process and reading its output. The mxr daemon stayed running. Each tool returned the newest 50 message IDs or all matches if fewer. We searched all exported messages. Notmuch received one Maildir without the original folder assignments. The benchmark rejects a comparison if the returned ID sets differ. The sender query avoids a tie at the 50th timestamp found in a trial run.

The homepage uses the same failed-build filter with JSON output and default folder exclusions. This comparison uses IDs and all folders. Neither test measures a remote Gmail request or predicts how long a different search will take.

## The first index build took 104.48 seconds in mxr and 77.08 seconds in Notmuch

We measured one build per tool. Notmuch read new Maildir files with the same dates, addresses, subjects and plain-text bodies. Each file used the mxr ID in a synthetic Message-ID. The export omits HTML, attachments and thread headers. We timed `notmuch new` with an empty index. For mxr we timed daemon startup from a copy of the populated SQLite database without a search index until a count query returned 200,000. The script checks readiness every half second. Both timings exclude data preparation.

These numbers measure how soon each tool can search its local input. They include different startup and parsing work. They do not isolate the index engines or measure sync.
