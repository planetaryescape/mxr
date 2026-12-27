# mxr — Search

## Philosophy

Search is navigation, not a mailbox filter bolted on later.

- lexical search stays exact and fast
- semantic retrieval is opportunistic recall expansion
- hybrid search should help without blurring away literal intent

Semantic search is an `mxr-platform` feature layered on top of the mail runtime. The default config enables semantic work opportunistically, but mail sync, read, labels, drafts, send, and export still fundamentally work without a semantic backend.

## Search modes

mxr has three search modes:

- `lexical`: Tantivy BM25 only
- `hybrid`: Tantivy BM25 + dense retrieval + Reciprocal Rank Fusion (RRF)
- `semantic`: dense retrieval only, with the same structured filters applied afterward

`lexical` remains the default search mode. Semantic retrieval may be enabled in config by default, but `hybrid`/`semantic` modes are explicit request modes and fall back to lexical ranking when dense retrieval is unavailable.

## Architecture

### Lexical engine

Tantivy remains the exact-search engine:

- BM25 ranking
- field boosts
- phrase and Boolean queries
- attachment filename lookup
- rebuildable on-disk index

The Tantivy index is rebuildable from SQLite.

### Semantic engine

Semantic retrieval lives in `mxr-semantic` and stays local:

- embeddings are generated locally
- vectors and chunk metadata are stored in SQLite
- the in-memory dense ANN index is rebuilt from SQLite
- model weights are cached locally under the mxr data dir

Dense retrieval is derived state, not a new source of truth.

Semantic failures must not break core mail workflows:

- sync still commits SQLite and Tantivy before semantic work runs
- semantic ingest errors are logged and treated as degraded platform state
- hybrid/semantic search falls back to lexical results when dense retrieval errors
- `--explain` includes a note describing semantic fallback behavior

## Semantic storage

Semantic search extends the canonical SQLite store with:

- `semantic_profiles`
- `semantic_chunks`
- `semantic_embeddings`

Important boundary:

- `semantic_chunks` is semantic-ready text storage
- `semantic_embeddings` is profile-specific derived data

Chunk ids stay stable per `message/source_kind/ordinal`. Embeddings are keyed by `chunk_id + profile_id`.

Replacing chunks for a message deletes the old chunks and cascades old embeddings for that message, so stale vectors do not survive content changes.

## What gets indexed

### Lexical

Tantivy indexes:

- subject
- sender name/email
- recipient email (`to`, `cc`, `bcc`)
- snippet
- message text: `text_plain` as stored, and `text_html` converted to text by the reader's built-in converter. Markup, CSS and scripts do not match. Quoted replies and signatures are searchable, because the index runs no removal steps: each one can drop words the reader shows. If the converter panics on a malformed part, that part is indexed as tag-stripped text and the rebuild logs a count. Rules matching still uses the raw body text.
- attachment filenames
- RFC 822 Message-ID header
- List-Id header
- Delivered-To / X-Original-To addresses
- rich content hints derived from body/html/list-id/attachment metadata
- labels
- IMAP-style keywords
- flags
- date
- size
- attachment presence
- calendar invite presence
- link presence/density
- user-label presence
- reply-later state

### Semantic

Dense retrieval indexes chunks derived from:

- header summary: subject + participants + snippet
- cleaned message body text
- attachment filename + mime summary
- extracted attachment text when local real-text extraction succeeds

Current semantic chunk source kinds:

- `Header`
- `Body`
- `AttachmentSummary`
- `AttachmentText`

### Attachment extraction scope

Semantic attachment extraction uses real text only:

- plain text attachments
- HTML attachments normalized to text
- Office docs
- spreadsheets
- PDFs with extractable text

Scanned PDFs go through local OCR (`pdftoppm` and `tesseract`, first four pages) when both programs are installed. Images are not read.

Skipped:

- image attachments
- scanned/image-only PDFs
- any `tesseract` / `pdftoppm` fallback path

If PDF text extraction fails, mxr skips semantic text extraction for that PDF.

## Query semantics

The user-facing query language does not change when semantic search is enabled.

The parser is the public `mail-query` crate. mxr re-exports its AST from
`mxr_search` for existing consumers, registers mxr-specific filters
(`is:owed-reply`, `is:reply-later`, and dynamic `is:$keyword` IMAP
keywords), then maps the AST onto local Tantivy/SQLite/semantic
execution. Parser support and backend support are intentionally separate
contracts: a query may be syntactically valid while execution maps it to
mxr's closest local semantics.

Examples:

```text
invoice
"deployment plan"
+unicorn
subject:quarterly report
body:house of cards
filename:roadmap
from:alice subject:invoice is:unread
from:alice -subject:spam
{from:amy from:david}
subject:(dinner movie)
holiday AROUND 10 vacation
deliveredto:alias@example.com
rfc822msgid:200503292@example.com
has:userlabels
has:drive
```

### Lexical semantics

Lexical search stays literal and field-aware through Tantivy.

Examples:

- `body:house of cards` means body-field lexical retrieval
- `subject:house of cards` means subject-field lexical retrieval
- `filename:house of cards` means attachment filename lexical retrieval

### Dense semantics

Dense retrieval now respects field intent where possible by constraining chunk source kinds:

- unfielded text / phrase: all chunk kinds
- `subject:`: `Header`
- `body:`: `Body`
- `filename:`: `AttachmentSummary` + `AttachmentText`

Examples:

- `body:house of cards`
  - lexical side searches body text literally
  - dense side searches body chunks only
- `subject:house of cards`
  - dense side searches header chunks only
- `filename:house of cards`
  - dense side searches attachment-origin chunks only

This is intentional recall control, not a promise that dense retrieval is exact Boolean field matching.

### Hybrid semantics

Hybrid mode keeps both paths:

1. lexical candidate generation
2. dense candidate generation
3. RRF merge

Literal lexical matches should usually remain stronger in the final ranking. Dense retrieval is there to broaden recall, not to overrule obvious exact hits.

### Structured filters

Structured filters stay authoritative and are never delegated to embeddings:

- `label:`
- `in:`
- `category:`
- `is:`
- `has:`
- `after:`
- `before:`
- `date:`
- `size:`
- `larger:`
- `smaller:`
- account scoping

If a query has no semantic text terms, or negates semantic text terms, mxr falls back to the lexical/filter path.

Known local-semantics caveats:

- `+word` is preserved as `QueryNode::Exact`. The text fields are not
  stemmed, so `+word` and plain `word` both match whole tokens only:
  `+running` does not match "runs". If a stemmed field is added later,
  `+word` needs an unstemmed mirror field to keep that meaning.
- Gmail color-star variants parse, but execute as boolean `is:starred`
  because mxr stores star state as a flag rather than per-color star
  metadata.
- `has:drive`, `has:document`, `has:spreadsheet`, `has:presentation`,
  `has:youtube`, and `has:inline` use indexed content hints from body,
  HTML, list-id, and attachment metadata. They do not inspect a remote
  Gmail-only attachment/link model at query time.

## Ranking

### Lexical ranking

Field boosts stay intentionally simple:

| Field | Boost |
|---|---:|
| subject | 3.0 |
| from_name | 2.0 |
| from_email | 2.0 |
| snippet | 1.0 |
| attachment_filenames | 0.75 |
| body_text | 0.5 |

### Hybrid ranking

Hybrid search uses RRF with `k = 60`.

Candidate windows:

- lexical: `max(limit * 4, 100)` outside pure lexical mode
- dense: `max((limit + offset + 1) * 8, 200)`

Dense retrieval runs on chunks, then collapses to the best score per message before fusion.

## Indexing lifecycle

Semantic lifecycle is intentionally split into four stages:

1. chunk extraction
2. chunk persistence
3. embedding generation
4. embedding persistence + ANN rebuild/use

Current behavior:

1. During sync, envelopes/bodies are stored and Tantivy is updated.
2. During the same sync pass, semantic chunks are prepared and persisted for changed messages, even if semantic retrieval is disabled.
3. If semantic is explicitly disabled or unavailable in the current binary, mxr stops there.
4. If semantic is enabled and the local backend/profile is available, mxr generates embeddings for the active profile from stored chunks and refreshes the dense ANN index.

### `enabled = false`

`[search.semantic].enabled = false` means:

- no dense retrieval
- no embedding generation
- no active ANN rebuild
- chunk preparation still happens during sync

### Later enablement

When semantic is turned on later:

- mxr installs the active local profile if needed
- backfills missing chunks for messages that do not already have them
- generates embeddings from stored chunks
- rebuilds the active ANN index

This makes enablement cheaper than rebuilding chunk text from scratch for every message.

### Practical lifecycle checks

Inspect current runtime state with:

```bash
mxr semantic status
mxr doctor --semantic-status
```

Practical rules:

- want to know if new mail is searchable now -> lexical is fresh after sync batch commit
- want to know if dense retrieval is ready -> check semantic status/profile readiness
- changed chunk extraction logic -> run semantic reindex

### Reindex

`mxr semantic reindex` and `mxr doctor --reindex-semantic` remain the full correctness path:

- rebuild chunks from message content
- regenerate embeddings for the active profile
- rebuild the ANN index

Use reindex when:

- chunk generation logic changes
- attachment extraction behavior changes
- profile content needs a full rebuild

A reindex re-extracts chunks for every message, but it only re-embeds a message
when the work is not already done: it skips messages whose stored chunks still
match the freshly extracted ones **and** already have embeddings for the active
profile at its current dimensions. That is what makes a reindex safe to run
after a sync has already indexed most of the mailbox, and what stops the
post-sync ingest queue and an explicit reindex from doing the same work twice.
A model revision change invalidates every stored vector, so the next reindex
re-embeds everything; the new revision is only recorded once the pass finishes,
which means an interrupted migration is retried rather than half-applied.

`mxr semantic reindex --force` skips that check and re-embeds every message. Use
it when the vectors themselves are suspect — a half-applied model migration, or
an index that returns nonsense — since the default pass has no way to tell a
wrong vector from a current one.

A reindex reports progress as it runs: `mxr semantic status --format json`
returns `status`, `progress_completed` and `progress_total` for the active
profile, updated every page, plus `runtime.queue_depth` for the background
ingest backlog. `runtime.power_saving` is `slower` or `paused` while a laptop's
battery holds the waiting work back (D276). In `mxr status`, the same field also
covers sorting older mail again. Only one index pass runs at a time; a profile
switch or backfill requested while one is running is refused rather than allowed
to overwrite its progress.

## Profiles and local models

Current local profiles:

- `bge-small-en-v1.5`
- `multilingual-e5-small`
- `bge-m3`

Rules:

- embeddings remain local
- model weights are cached locally
- enabling semantic installs the active profile if missing
- switching profiles rebuilds embeddings for the new profile from stored chunks
- profile identity is stored with each embedding row

## Fallback behavior

Fallback behavior should stay boring and honest:

- if semantic support is unavailable in the binary, fallback is lexical
- if semantic is disabled in config, fallback is lexical
- if semantic query extraction yields no text, fallback is lexical
- if semantic query extraction hits negated semantic terms, fallback is lexical
- if dense retrieval returns no candidates in hybrid mode, lexical results still win
- if dense retrieval returns no candidates in semantic mode, fallback is lexical

`mxr search --explain` reports requested mode, executed mode, candidate counts, semantic query text when used, and fallback notes.

### When the lexical index is unavailable

The daemon reads the index's availability once per page (`SearchServiceHandle::availability`): `Stopped` when the worker task has ended, `Rebuilding` while a reindex holds its guard (the index is wiped, then refilled from SQLite, so it holds part of the mail), otherwise `Ready` with an epoch that changes whenever a rebuild starts or ends. A page is answered whole by one side: the epoch is checked again after the index query, and a query that straddled a stop or a rebuild is discarded and rerun (at most three times) or answered whole from SQLite. A page is never part index, part SQLite, and an index that simply finds nothing is never a reason to fall back.

`Search` and `RunSavedSearch` then answer from `messages_fts` (`02-data-model.md`) when the whole query is something it can run:

| Supported | Refused, by name |
|-----------|------------------|
| words and `+words` (subject, sender name, snippet; a compound like `alpha-beta` needs every token, as in the index), "phrases" (adjacent tokens in one column) | `to:` `cc:` `bcc:` `body:` `filename:` `list:` `deliveredto:` `rfc822msgid:` |
| `subject:` (phrase in the subject), `from:` (the whole sender address, exact and case-insensitive; a bare name matches nothing, as in the index) | `is:` `has:` `in:` filters (except `in:anywhere`), `label:` `category:` |
| AND of the above | OR, NOT and `-term`, `AROUND` |
| `in:anywhere` (asks for Trash and Spam, so the default exclusion is not applied); the default Trash and Spam exclusion | `after:` `before:` `date:` `older_than:` `size:` |

Results are newest first (oldest first when a client asks for date ascending, as the web app's Oldest sort does), whatever mode was asked for; the score is 0. The reply carries `degraded: { reason: index_stopped | index_rebuilding, searched_fields: [subject, sender, preview] }` and no other reply does. The CLI prints the line on stderr in every format and carries the field in JSON; the TUI replaces the count line under the query; the web app shows it under the search controls. All of them use `SearchDegraded::notice()`: "Search is limited while the index is unavailable: subject, sender and preview only. Restart the daemon or run `mxr doctor --reindex`." (while rebuilding: "...while the index is rebuilding: ... Full search returns when the rebuild finishes.").

Saved-search and subscription lists in the web app carry the same `degraded` notice in their `mailbox` response. A refused query, and every request with no limited form (`Count`, `SearchAggregation`, saved-search badges, triage), fails with code `search_index_unavailable` and the same sentence naming what cannot run. `--search` selections for mutations are refused the same way: acting on a narrower set than the query means would skip mail. Other daemon features that read the index directly (`whois`, `expert`, recipient suggestions, Archive ask) keep failing while it is down.

## Saved searches

Saved searches persist their search mode.

That means:

- one saved search can stay `lexical`
- another can opt into `hybrid`
- another can use `semantic`

Mode is part of the saved search behavior, not a global toggle.

## Operator notes

- Semantic search is a real mxr platform feature, not a required mail primitive.
- Embeddings are local by default and by design.
- OCR covers scanned PDFs only, and only where `pdftoppm` and `tesseract` are installed.
- Hybrid search is pragmatic, not magical.
- When docs conflict with code, prefer code, then update docs.
- See [sync-index-lifecycle-audit.md](sync-index-lifecycle-audit.md) for the end-to-end lifecycle audit.
- See [semantic-search-audit.md](semantic-search-audit.md) for the semantic-only cleanup audit behind this document.
