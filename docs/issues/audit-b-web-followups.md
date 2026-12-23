# Audit B web follow-ups

**Status:** open · **Found:** 2026-10-08 at `3f038c4f` on `fix/audit-b-web-p0`

Re-checked 2026-11-05 on `fix/web-small-followups` (base `d574d0e29`). All three items remain, and each one turns on a design choice that this file leaves open: which hosts mount in the no-account frame, what the neutral frame shows while the first account query is pending, and whether onboarding shows the offline banner. No small change settles them, so they stay here.

## ⌘K, `/` and `c` can suspend shortcuts during onboarding

In the no-account frame, `AppShell` mounts only `HelpDialog`; the palette,
search and compose hosts are rendered only in the full shell
(`clients/web/src/components/AppShell.tsx:153-171,242-249`). Their actions still
set modal or compose state (`clients/web/src/lib/actions/navigationActions.ts:61-107`),
and `useKeyDispatcher` treats that state as keyboard ownership
(`clients/web/src/hooks/useKeyDispatcher.ts:22-31`). The dispatcher then drops
keyboard actions (`clients/web/src/lib/keys/dispatcher.ts:92-105`). Onboarding
still works through the visible form, but those shortcuts stop working until
the host can mount. Consider guarding these actions in the no-account frame
or mounting their hosts there.

## The first account query briefly shows the full shell

Before `fetchAccounts` returns, `accounts.data` is undefined and
`noAccounts` is false, so the first render takes the full-shell branch
(`clients/web/src/components/AppShell.tsx:99-105,158`). The zero-account frame
appears after the empty result arrives. The test that waited for
that switch (`AppShell.test.tsx`) was removed in the 2026-11-22 test cull. Consider keeping the frame neutral while the first account query
is pending.

## The no-account frame omits connection status

The minimal frame does not render `OfflineBanner`
(`clients/web/src/components/AppShell.tsx:153-171`); the full shell renders it
above the route (`clients/web/src/components/AppShell.tsx:222-229`). The banner
communicates a stopped daemon, a protocol mismatch, or a prolonged stream
disconnect (`clients/web/src/components/OfflineBanner.tsx:10-16,32-69`). Consider
providing that status during onboarding as well.
