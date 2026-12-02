# Unbinding a key crashes the web view that shows it

**Status:** open · **Found:** cubic review of PR #1065 · **Severity:** should-fix

## What happens

keys.toml can give an action no key: an empty string means "no key"
(`crates/keymap/src/keys_file.rs:128`), and Settings offers it ("will have no
key; the palette still runs it"). The served keymap then carries `keys: []`
for that action, and `withServedKeys` stores the empty list
(`apps/web/src/lib/actions/definition.ts`).

`definedShortcut(id)` throws when the served keys are empty. About 25 calls
read it while rendering, so unbinding one of those actions throws during
render. The top bar reads `shell.compose` and `assistant.toggle`, so unbinding
either one breaks the app shell. Other callers are `page.controls` in `Page`,
the Messages filter bar, the Now rows, the Reading, Updates, Snoozed, Reply
later and Arrivals views, and the reader view switch.

PR #1065 fixed the sidebar, the nav map, the move dialog, the new-sender note,
the assistant hints and the compose keys. `definedKeys` now returns `[]` for an
unbound key and throws only when keymap.toml itself gives the action no key.

## Fix

Read these keys with `shownShortcut(id)` and leave the key out of the copy
when it is undefined, as `withKey` does. Today `definedShortcut` throws when
the served keys are empty. Change it as `definedKeys` was changed: throw only
when keymap.toml itself gives the action no key.

## Test

Add a Vitest case to `apps/web/src/lib/actions/remappedKeys.test.tsx` that
unbinds `shell.compose` and renders the top bar.
