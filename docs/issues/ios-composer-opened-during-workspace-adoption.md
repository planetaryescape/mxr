# A composer opened while the app adopts a new workspace cannot save

**Status:** open · **Found:** CodeRabbit review of PR #1350, 20 December 2026 · **Severity:** minor

## What happens

The root `MxrAPIClient` adopts a new workspace identity when a response
carries a different `x-mxr-workspace` header. It then tells `AppStore`
through `observeWorkspaceChanges`, and `AppStore.adoptClientCredentials`
updates `credentials` on the main actor.

A composer opened between those two steps builds its `DraftProfile` from the
old `AppStore.credentials`. Its bound client then fails every call with "The
connected mailbox changed." because the root client already has the new
identity. After `AppStore` catches up, `profile.store` returns nil, so the
composer also stops saving on the phone. Closing and reopening the reply
works.

## Why it is not fixed by rebinding

A reply started in one workspace must never be saved or sent in another.
`switchingMailboxesBeforePreparationDoesNotSaveOrSendTheReply` in
`apps/ios/Tests/HeldSendDeliveryTests.swift` checks this. Rebinding a
composer to the new identity when it starts breaks that rule, because the app
cannot tell a composer opened in the gap from one opened before the switch.

## Fix option

Record when the root client adopted the identity and when each
`DraftProfile` was made. When a composer starts, rebind its profile only if it
was made after the adoption.
