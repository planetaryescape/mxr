---
candidate: mail-judge
status: published
last_reviewed: 2026-12-15
---

# The mail classifier does not need mxr

`mail-judge` reads one email and says which piles it belongs to:
Messages, Notices or Newsletters, and on top of that Todos and Records (D199).
It is deterministic, runs on the device and depends on
`mail-signs`, `regex`, `aho-corasick` and optionally `serde`. [Its README](https://github.com/planetaryescape/mail-judge/blob/main/README.md) has the steps and
the public contract.

| In the crate | In mxr |
|---|---|
| signs, phrases, weights, word table and the decision for each of the five piles | your moves, sender choices and rules, and their order |
| header reading: sending service, work tool, list, bulk and reply marks | correspondence history, contacts and the store queries behind them |
| HTML page to visible text, and quoted replies | "Copied" and group threads (`conversation_shape.rs`) |
| address rules: role, no-reply, notifying, newsletter | stored assessments, policy versions, reconciliation |
| bank alert and billing document checks | signature removal (`mxr-reader`) |
| the fitter, invented emails and label policy | the names on screen, the wording of reasons, and the rules of To Do and Archive |

`mail_kind.rs` in the daemon maps the crate's types to mxr's.

## mxr uses version 0.1.0 from crates.io

- [mail-judge on crates.io](https://crates.io/crates/mail-judge/0.1.0) and [its repository](https://github.com/planetaryescape/mail-judge)

The daemon keeps its own copy of the benchmark emails in [the test fixtures](../../../crates/daemon/src/handler/tests/mode_bench/held-out.jsonl). The [training guide](https://github.com/planetaryescape/mail-judge/blob/main/training/README.md) explains how to use mxr for retraining.

## Original assessment before publication

[The original assessment](https://github.com/planetaryescape/mxr/blob/bc5f3fac4aa762f6741464a45aebb151d881e301/docs/extractable-crates/15-mail-judge.md) records the proposed four-week trial and release criteria. The first publication preceded that trial.
