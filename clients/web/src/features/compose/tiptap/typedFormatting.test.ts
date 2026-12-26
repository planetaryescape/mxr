/* @vitest-environment jsdom */

import { Editor } from "@tiptap/react";
import StarterKit from "@tiptap/starter-kit";
import { expect, test } from "vitest";

import { TYPED_RULES, TypedFormatting } from "./typedFormatting";

function typed(words: string): string {
  const editor = new Editor({
    extensions: [StarterKit, TypedFormatting],
    enableInputRules: TYPED_RULES,
  });
  for (const letter of words) {
    const { from, to } = editor.state.selection;
    const handled = editor.view.someProp("handleTextInput", (handle) =>
      handle(editor.view, from, to, letter, () => editor.state.tr.insertText(letter, from, to)),
    );
    if (!handled) editor.view.dispatch(editor.state.tr.insertText(letter, from, to));
  }
  const html = editor.getHTML();
  editor.destroy();
  return html;
}

test.each([
  ["2 * 3 * 4 = 24", "<p>2 * 3 * 4 = 24</p>"],
  ["It costs ~~50 or ~~60", "<p>It costs ~~50 or ~~60</p>"],
  ["*5 stars * ok", "<p>*5 stars * ok</p>"],
  ["a ** b ** c", "<p>a ** b ** c</p>"],
  ["some *words* here", "<p>some <em>words</em> here</p>"],
  ["_a_ **b** ~~c~~", "<p><em>a</em> <strong>b</strong> <s>c</s></p>"],
])("typed signs become formatting only around words: %j", (words, html) => {
  expect(typed(words)).toBe(html);
});
