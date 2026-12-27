---
title: Semantic search
description: Operate mxr's local, opportunistic semantic search layer.
---

## What it is

mxr supports three search modes:

- `lexical`
- `hybrid`
- `semantic`

Semantic search is an `mxr-platform` feature layered on top of the core mail runtime. The default config enables semantic work opportunistically, but `lexical` remains the default search mode and the immediate correctness path.

- mail still works without it
- embeddings stay local
- hybrid keeps lexical BM25 and adds dense recall with RRF
- scanned PDFs are read with OCR when [Poppler and Tesseract](#scanned-pdfs-need-poppler-and-tesseract) are installed; images are not
- dense retrieval falls back to lexical ranking when unavailable or unhealthy

## What gets indexed semantically

mxr prepares semantic chunks from:

- subject/participants/snippet
- cleaned message body text
- plain text attachments
- HTML attachments normalized to text
- Office docs
- spreadsheets
- PDFs with extractable text
- passages you [highlighted in Newsletters](/guides/newsletters/#highlight-what-you-want-to-keep), one chunk each with its note, so a search finds the passage you kept rather than the window it fell in

The cleaned body now also drops quoted history marked by Gmail, Apple Mail
and Outlook in HTML mail, so a reply's chunks hold what it said rather than
the message it quoted.

Per-mode index recipes are on the way. The Messages recipe (each message's
new text prefixed with the person and topic, "Samir Patel · Contract
renewal", plus the conversation's gist) is defined in code as version 1;
search keeps today's chunks until a retrieval eval on real mail shows the
recipe finds more.

### Scanned PDFs need Poppler and Tesseract

When a PDF holds almost no text, mxr runs `pdftoppm` (from Poppler) and
`tesseract` on your machine and reads the first four pages. Todos, Records,
Deliveries and this index share that reader. mxr does not install the two
programs. Check that both are on the `PATH` that the daemon uses:

```bash
command -v pdftoppm tesseract
```

Without them, mxr skips the scanned PDF. The Intel Mac build has no other PDF
reader, so it needs them for every PDF, and it does not read Word or Excel
files. mxr never reads the text in image
attachments.

### Attachments are indexed once they are on disk

For most mail that means once you open them. mxr downloads some files ahead of
time, so their text is indexed too: the PDFs of [records](/guides/records/),
and files that look like bills or dispatch notes. They stay within
[`records.pdf_budget_mb`](/reference/config/#records) (512 MB by default). With
[`general.auto_download_attachments`](/reference/config/#auto_download_attachments)
on, mxr downloads the attachments of all synced mail and indexes them. Run
`mxr semantic reindex` to index files that you opened before you turned it on.

### Records' emails get one more chunk

An email that is a record's source gets a field chunk beside its header:
the record's kind, issuer, what it is, its reference and its place
("record booking TAP Air Portugal LHR -> LIS TP1357 K7QX2M Lisbon"). When
new mail is filed, its emails are ingested again so the chunk lands even if
the semantic worker read them first, and a prefetched PDF triggers the same;
chunks that didn't change are not embedded again. Records filed from older
mail get their chunk at the next reindex (`mxr semantic reindex`).
Reference numbers also stay in the keyword index, so exact matches like
`402-118` keep working in lexical and hybrid search.

## Default config

```toml
[search]
default_mode = "lexical"

[search.semantic]
enabled = true
auto_download_models = true
active_profile = "bge-small-en-v1.5"
```

Use hybrid or semantic mode explicitly when you want dense recall:

```bash
mxr search "house of cards" --mode hybrid
mxr search "house of cards" --mode semantic
```

Check runtime readiness with:

```bash
mxr semantic status
```

## First profile activation expectations

On first profile activation, mxr may:

1. install/download the selected local model
2. backfill missing semantic chunks
3. generate embeddings from stored chunks
4. rebuild the dense ANN index

This can take longer than a normal search. After that, sync keeps semantic chunk prep warm for changed messages. If model/profile work fails, lexical search still works.

## Indexing slows down on battery

While a macOS or Linux laptop runs on its battery, background semantic indexing works a quarter of the time at most. At 20% charge or less, it pauses. It returns to full speed within 30 seconds of plugging in. There is nothing to configure.

New mail still arrives, and lexical search finds it at once. Semantic search finds it when indexing catches up. A `mxr semantic reindex` that you start yourself always runs at full speed.

After an update changes how mxr sorts mail, it sorts older mail again. That work slows down and pauses in the same way. New mail is still sorted when it arrives.

`mxr status` says when the battery slows or pauses either job. `mxr semantic status` says it for semantic indexing.

## When semantic search is ready

Lexical search freshness and semantic readiness are different things:

- sync writes mail to SQLite immediately
- lexical search is fresh after the sync batch commit
- semantic chunks are also persisted after sync
- semantic search becomes ready when the active profile has embeddings + ANN state
- hybrid/semantic search falls back to lexical ranking when dense retrieval is unavailable

Use:

```bash
mxr semantic status
mxr doctor --semantic-status
```

to see whether the active profile is actually ready.

## What explicit `enabled = false` means

`enabled = false` does **not** mean semantic-ready data is absent.

Current behavior:

- sync still prepares semantic chunks for changed messages
- embeddings are not generated
- dense retrieval is off
- lexical search still works normally

That makes later enablement cheaper.

## Turn semantic back on later

Typical flow:

1. explicitly run with `enabled = false` for normal sync/read/search
2. later enable or `mxr semantic profile use ...`
3. mxr reuses stored chunks, backfills only missing ones, then builds embeddings

Use `mxr semantic reindex` after chunk extraction changes, after an embedding backend upgrade, or to finish an interrupted rebuild. It reuses vectors that are current for the active backend.

## Status, profiles, and reindex

Inspect current status:

```bash
mxr semantic status
mxr doctor --semantic-status
```

Install a profile without switching:

```bash
mxr semantic profile install multilingual-e5-small
```

Switch profiles:

```bash
mxr semantic profile use multilingual-e5-small
```

Rebuild:

```bash
mxr semantic reindex           # resumable; skips messages already embedded for this profile
mxr semantic reindex --force   # re-embed everything, current vectors included
mxr doctor --reindex-semantic
```

An ordinary `mxr semantic reindex` is idempotent and stepped: it walks the corpus, skips messages whose chunks and embeddings already match the active profile, and persists its position as it goes, so re-running one that was interrupted picks up where it stopped rather than starting over. Only one index pass runs at a time — a second request joins the pass in flight.

After an embedding backend upgrade, background backfill starts rebuilding the whole profile on the next sync cycle without waiting for an idle mailbox, and marks its vectors current once the pass finishes. Until that migration finishes, semantic searches fall back to lexical ranking and `--explain` notes the request to run `mxr semantic reindex`. Run `mxr semantic reindex` to start the rebuild immediately; the normal pass also replaces every vector from the older backend. An interrupted migration keeps its old revision and retries the whole profile.

Reach for `--force` only to recover a corrupt or half-migrated index, or after a change to chunk extraction that makes the stored vectors wrong rather than missing. On a large mailbox it re-embeds every message, which is the slowest thing mxr does.

Watch it from another shell:

```bash
mxr semantic --format json status \
  | jq -r '.profiles[] | "\(.profile) \(.status) \(.progress_completed)/\(.progress_total)"'
```

What you get: one line per installed profile with its status and how far its index pass has got.

## Query examples

```bash
mxr search "house of cards" --mode hybrid
mxr search "body:house of cards" --mode hybrid --explain
mxr search "subject:house of cards" --mode hybrid --explain
mxr search "filename:house of cards" --mode hybrid --explain
```

Current dense source intent:

- unfielded text: all chunk kinds
- `subject:`: header chunks
- `body:`: body chunks and Newsletters highlights
- `filename:`: attachment-origin chunks

Lexical search still handles literal field matching. Dense retrieval broadens recall inside the intended source area.

## Fallback behavior

mxr falls back to lexical behavior when:

- semantic support is unavailable in the binary
- semantic is disabled
- dense retrieval errors
- the query has no semantic text terms
- the query negates semantic text terms
- dense retrieval returns no candidates

Use `--explain` to see the requested mode, executed mode, dense/lexical candidate counts, and fallback notes.
