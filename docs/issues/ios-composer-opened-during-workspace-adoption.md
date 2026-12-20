# The iPhone composer keeps the mailbox it opened with

**Fixed in the iPhone composer.** Found during review of PR #1350 on 20 December 2026.

The gateway can change `x-mxr-workspace` before the app refreshes the mailbox.
In that interval, opening a composer could bind it to an old workspace. Its
first request failed, and the phone stopped saving the draft when the app
caught up.

## How the composer chooses a mailbox

`DraftProfile.openingComposer` reads the gateway client’s current credentials
before the editor accepts text. Opening a saved reply uses that same workspace
to look up the local copy. Once the draft exists, a mailbox change blocks
saves, uploads and sends. The writer can copy the text and reopen the original
mailbox.

## How to check both cases

Run `HeldSendDeliveryTests` in `apps/ios/Tests`.

- `aComposerOpenedBeforeTheStoreCatchesUpBindsToTheAdoptedWorkspace` checks the workspace on the first request.
- `aNewReplyUsesTheGatewaysWorkspaceBeforeTheNextMailboxRefresh` checks both copies of a saved reply.
- `switchingMailboxesBeforePreparationDoesNotSaveOrSendTheReply` checks that typing before the switch leaves both mailboxes untouched.
- `aPreparedSendCannotFollowAWorkspaceChange` checks that a pending send makes no request to the new mailbox.
