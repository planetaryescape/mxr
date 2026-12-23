# Raycast sets the reply editor height from its contents

**Status** The height limit still affects the optional Raycast form. The default editor opens [a resizable window](../../clients/raycast/ReplyComposer/Sources/ReplyComposer/ReplyWindow.swift) with the draft beside the original message.

Choose **Reply Editor → Raycast Form** to check the workaround below. Press **⌘⇧E** to move the same reply into the larger editor.

[Form.TextArea](https://developers.raycast.com/api-reference/user-interface/form) has no minimum height. An empty field measured 184 pixels high on a Retina display. A multiline placeholder made it taller until the first keystroke.

`replyText.ts` opens the field with twelve line separators after the reply. The field measured 448 pixels high both when empty and with a ten-line reply. Preview, draft updates and sending use the reply text alone.

Selecting all the text can also copy the blank lines. If you replace the whole field or type in those lines, Raycast sizes the editor to the new text. Adding the lines again while typing moves the cursor. Recreating the field breaks Undo.

Remove the extra lines when Raycast supports a minimum height. Check a blank reply, a signature, a long reply, selecting and replacing the text, and returning from Preview with ⌘D.
