# The rules list has no last-run time or match count

**Status:** open · **Found:** iPhone rules parity build, 17 December 2026

## What is missing

The iPhone Rules list shows each rule's name, on or off state, condition,
actions and priority. It cannot show when a rule last ran or how many messages
it matched, because the server does not send those fields.

- `GET /api/v1/platform/rules` (`crates/web/src/lib.rs`, `rules`) returns
  `mxr_store::row_to_rule_json` plus `condition` and `action`
  (`crates/daemon/src/handler/rules.rs`, `list_rules`). The row has no
  `last_fired_at` or `fire_count`.
- The web client type `RuleListItem` in `apps/web/src/features/rules/api.ts`
  declares optional `last_fired_at` and `fire_count`, but the web list does not
  render them, and the server never fills them.
- `GET /api/v1/platform/rules/history?rule=` returns the 20 newest runs for one
  rule. Clients could derive a last-run time from it, but only with one request
  per rule.

## What would settle it

Add `last_fired_at` and `fire_count` to the rule list response from
`rule_logs`, then show them in the web and iPhone lists.

## Also noticed

The web editor offers `spam` and `move:Archive` as action presets. The server's
`parse_rule_action_string` (`crates/daemon/src/handler/rule_forms.rs`) rejects
both with "Unsupported action", so saving a rule with either preset fails. The
iPhone editor leaves those two presets out.
