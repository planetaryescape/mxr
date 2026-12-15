# Raycast drops keyboard focus when the reply preview closes

**Status** Mitigated on macOS with Raycast API 2.16.0, 15 December 2026.

In a reply, place the cursor inside a word. Press ⌘D twice and type a letter.
Raycast keeps the draft but gives focus to the window. The letter never
reaches the editor.

Calling `focus()` in `onPop`, on the next event loop turn or when the preview
unmounts all gave the same result. `ReplyForm.tsx` waits 50 ms for Raycast
to restore the form before it returns focus to the editor. The next letter
then lands at the original cursor position.

Remove the delay when Raycast restores focus itself or exposes a callback
after navigation. Check the same sequence with the keyboard and the Back
button.
