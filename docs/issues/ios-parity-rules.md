# The rules list has no last-run time or match count

**Status:** fixed · **Found:** iPhone rules parity build, 17 December 2026 · **Fixed:** branch `t3/mxr-ios-r2-data`, commit 259b47ed4

## What was missing

The iPhone and web Rules lists could not show when a rule last ran or how many
messages it matched, because `GET /api/v1/platform/rules` did not send
`last_fired_at` or `fire_count`.

The web editor also offered `spam` and `move:Archive` as action presets, but the
server's `parse_rule_action_string` (`crates/daemon/src/handler/rule_forms.rs`)
rejected both with "Unsupported action". The iPhone editor left them out.

## Fix

- `Store::rule_fire_stats` (`crates/store/src/rules.rs`) reads every rule's
  newest successful run and its count of successful runs from
  `rule_execution_log` in one `GROUP BY` query. A failed run is not a match, so
  it changes neither value.
  `list_rules` (`crates/daemon/src/handler/rules.rs`) adds `last_fired_at`
  (`null` when the rule never ran) and `fire_count` (`0`) to each rule.
- The web list shows "ran 2 hours ago · 14 matches" or "never ran" next to the
  priority. The iPhone list shows "Ran 2h ago · 14 matches" or "Never ran".
- `RuleAction` has `Spam` and `Move { label }` (`crates/rules/src/action.rs`).
  The daemon form parser and the CLI accept `spam` and `move:NAME`, and saved
  rules read back as the same strings.
- The rule engine (`crates/daemon/src/loops.rs`, `execute_rule_action`) runs
  them like the mail `Spam` and `Move` mutations: `spam` adds `SPAM` and
  removes `INBOX`; `move:NAME` adds the label or folder `NAME` and removes
  `INBOX`. Gmail labels and IMAP folders both go through `ModifyLabels`.
  `move:Archive` archives when the account has no label of that name (Gmail).
  An unknown label fails the run with "Label not found: NAME" in the rule
  history. The local labels change at the same time.
- The iPhone editor offers `move:Archive` and `spam` again.

Tests: `crates/daemon/src/handler/tests/rule_actions.rs`,
`rule_fire_stats_count_successful_runs_and_keep_the_newest_success` in
`crates/store/src/tests.rs`, `parse_actions_accepts_spam_and_move` in
`crates/cli/src/commands/rules.rs`, `apps/web/src/features/rules/actionList.test.ts`
and `apps/ios/Tests/MxrRulesTests.swift`.
