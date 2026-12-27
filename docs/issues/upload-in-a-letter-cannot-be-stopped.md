# An upload in a letter cannot be stopped

**Status:** open · **Severity:** should-fix · **Found:** 2026-12-26 (round 17 review of the web app)

A file that uploads in a letter has no button to stop it. Until it ends, Send,
Attach, Discard and Close wait. Send and Close say why. Discard does not.

mxr gives each part of a file two minutes to arrive. After that, it says
"Couldn't attach" and the letter is free again. With several files on a dead
network, the person waits two minutes for each one.

## Likely fix

- Put a stop button on the row of the file (`features/compose/session/useComposeAttachments.ts`).
- Stop the other files when one gets no answer.
- Say why Discard waits, as Send does.

## Done when

- A person can stop one file, and the text and the other files stay.
- Send, Discard and Close work at once after that.
