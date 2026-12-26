import { getSchema } from "@tiptap/core";
import StarterKit from "@tiptap/starter-kit";
import { marked } from "marked";
import { expect, test } from "vitest";

import { letterDoc, letterSource } from "./letterMarkdown";

const schema = getSchema([StarterKit]);

function reopened(source: string) {
  const doc = schema.nodeFromJSON(letterDoc(source));
  doc.check();
  return letterSource(doc.toJSON());
}

test.each([
  "",
  "Hello Noor.\n\nSee you on Monday.",
  "\n\nA letter that starts lower.",
  "a\n\n\n\nb",
  "Best,  \nSam  \nLong Test Ltd",
  "**bold** and _it_ and `code` and ~~gone~~",
  "**bold with _both_ inside**",
  "un*frigging*believable",
  "- one\n- two\n  - inner\n  - inner two\n- three",
  "3. three\n4. four",
  "- one\n\n  more of one\n- two",
  "> quoted\n>\n> more **words**\n\nafter",
  "## A heading\n\ntext",
  "one\n\n---\n\ntwo",
  "```js\nconst a = `b`;\n\n- not a list\n```",
  "[the plan](https://x.test/a_b?c=1&d=2) https://bare.test/a_b me@x.test <https://z.test>",
  '[the plan](https://x.test "Title") and [another][ref]\n\n[ref]: https://ref.test',
  "5 * 3 * 2 = 30, snake_case_name, R&D, R&amp;D, 1 < 2 and \\*stars\\*",
  "Fish & <b>chips</b> ![pic](cid:abc)",
  "  indented text",
  "Ends with a `` tick ` `` mark",
])("a letter comes back as it was written: %j", (source) => {
  expect(reopened(source)).toBe(source);
});

test.each([
  ["Best,\nSam\nLong Test Ltd", "Best,  \nSam  \nLong Test Ltd"],
  ["Things:\n* one\n* two", "Things:\n\n- one\n- two"],
  ["__bold__ and *it*", "**bold** and _it_"],
])("a letter written another way reads the same: %j", (source, tidy) => {
  expect(reopened(source)).toBe(tidy);
  expect(reopened(tidy)).toBe(tidy);
});

test.each(["| a | b |\n|---|---|\n| 1 | 2 |", "- [ ] call Noor\n- [x] write Sam", "Sam\n--\nLtd"])(
  "what this editor cannot draw still sends the same way: %j",
  (source) => {
    const tight = (text: string) => String(marked.parse(text)).replace(/\s|<br>/g, "");
    expect(tight(reopened(source))).toBe(tight(source));
  },
);

const text = (words: string, ...marks: string[]) => ({
  type: "text",
  text: words,
  marks: marks.map((type) => ({ type })),
});

test("formatted words with spaces at their ends still send as formatted", () => {
  const source = letterSource({
    type: "doc",
    content: [
      {
        type: "paragraph",
        content: [
          text("Read "),
          text("this ", "bold"),
          text("now ", "bold", "italic"),
          text("Sam"),
        ],
      },
    ],
  });
  expect(source).toBe("Read **this _now_** Sam");
  expect(marked.parseInline(source)).toBe("Read <strong>this <em>now</em></strong> Sam");
});

test("a bold word keeps its bold when punctuation touches the next word", () => {
  const source = letterSource({
    type: "doc",
    content: [{ type: "paragraph", content: [text("Note:", "bold"), text("bring milk")] }],
  });
  expect(marked.parseInline(source)).toBe("<strong>Note</strong>:bring milk");
});
