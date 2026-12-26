# Large Hybrid and Meaning searches can skip messages between pages

**Status:** open · **Severity:** medium · **Found:** 2026-12-25 (review of #1493)

A search in Hybrid or Meaning mode first collects the most relevant matches,
then sorts them by date, then cuts a page. The number it collects grows with
the page (`requested_window` in
`core/daemon/src/handler/diagnostics/search_execute.rs`). On page 2, new
matches that are recent land in the positions of page 1, so no page shows them.
**Select all** then selects every row on show, but not every match.

A simulation of a Hybrid search with 1,000 matches lost about 60 of them. Up
to about 600 matches the pages were complete. Exact mode, the default, sorts
in the index and is not affected.

One way to fix it: keep the collected set of the first page for the life of the
search, and cut every later page from that set.
