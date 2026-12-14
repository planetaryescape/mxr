---
candidate: mail-judge
status: in-repo crate, not published
decision: publishing waits for the gate in "Decide to publish"
mxr_source: crates/mail-judge
last_reviewed: 2026-12-14
---

# The mail classifier does not need mxr

`crates/mail-judge` reads one email and says which piles it belongs to:
Messages, Notices or Newsletters, and on top of that Todos and Records (D199).
It is deterministic, runs on the device and depends on no mxr crate, only on
`regex` and `aho-corasick`. Any Rust project can use it today from this
repository. [Its README](../../crates/mail-judge/README.md) has the steps and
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

## The publishing bar: two of three pass

| Test ([lesson 10](../extracted-crates/lessons/10-publishing-bar.md)) | Today | Why |
|---|---|---|
| Real gap | Pass, to confirm before publishing | crates.io has spam filters (`bayespam`, `mailrs-bayes`) and `relay-rover` 0.1.1, which puts mail into purpose categories with regular expressions. None of them says whether a person wrote the email and why. Searched 2026-12-13. |
| Non-trivial | Pass | 103 signs, 11 languages, fitted weights, and a benchmark by authors the fit never saw |
| Production-credible seed | Not yet | No release has shipped it. It needs a release on real mailboxes first. |

## What is left before it can be published

**Free the fitter from the daemon.** `fit.py` reads the signs from the
daemon's test binary, because the test that damages emails (removed headers,
changed addresses) lives there. Move that test into the crate. The fit then
builds only the small crate.

**Fuzz the header and page readers.** They take text from strangers.

**Decide to publish.** All of these must hold:

- the in-repo crate has shipped in an mxr release and run on real mail for
  four weeks, with no change to the public types;
- on a real-mail sample that nobody tuned against, macro-F1 is at least 95
  and no more than 1 in 100 notices or bulk emails reaches Messages;
- it beats `relay-rover` and a List-Unsubscribe-only rule on
  `emails/held-out`, and the README shows the table;
- the name is settled and free.

**Publish.** Follow
[the external-repo plan](../extracted-crates/implementation/05-mailbox-formats-external-repo.md):
new repository, MIT or Apache-2.0, CI publishes on a tag, then mxr consumes
it from crates.io.

## Risks

- **New weights change answers.** A patch release may sort the same email
  differently. Semver policy: a refit is a minor release, and the changelog
  gives the benchmark before and after. `judge::WEIGHTS_VERSION` lets a caller
  know when to sort stored mail again, as mxr's policy version does. The
  constant does not exist yet.
- **Private mail must never enter the crate.** The weights learned from
  invented emails and from counts of one owner's labelled mail. The counts
  stay on that machine and keep only ordinary words that at least 20 sender
  domains use. [The training notes](../../crates/mail-judge/training/README.md#private-mail-stays-out-of-the-repository)
  have the rule.
- **Package size.** The invented emails take 5.3 MB. The published crate
  leaves them out (`exclude`) and ships the 655 KB word table.
- **Bulk senders can read the signs.** They can also read mxr, which is
  public. The benchmark's disguised mail measures this.

## Unresolved questions

1. Name. `postroom` (where an office sorts its incoming mail) and
   `mail-judge` are both free on crates.io. I suggest `postroom`, with "email
   classification" in the description.
2. Does the crate offer per-user learning, or does that stay in mxr? I suggest
   mxr until round 2 of the classifier work shows what learning needs.
3. npm and WASM: the [publishing strategy](00-publishing-strategy.md) asks for
   each candidate. I suggest Rust first, and WASM when someone asks.
