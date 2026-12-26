/* @vitest-environment jsdom */

import { getSchema } from "@tiptap/core";
import StarterKit from "@tiptap/starter-kit";
import { marked } from "marked";
import { expect, test } from "vitest";

import { AsWritten, letterDoc, letterSource } from "./letterMarkdown";

const schema = getSchema([StarterKit, AsWritten]);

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
  "5 * 3 * 2 = 30, snake_case_name, R&D, 1 < 2 and \\*stars\\*",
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
  ["R&amp;D and 5 \\* 3", "R&D and 5 * 3"],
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

test.each([
  "2*3*4",
  "Hello <Name>",
  "mxr sync <account>",
  "# hash",
  "* star",
  "> quoted",
  "1. first",
  "- - -",
  "---",
  "```",
  "| a | b |",
  "[x]: https://x.test",
  "![pic](cid:abc) [a](b)",
  "\\*not stars\\*",
  "R&amp;D &copy; 2026",
  "    four spaces",
  "__init__ and `ticks`",
  "~~tilde~~",
])("typed text is sent as it looks: %j", (typed) => {
  const doc = { type: "doc", content: [{ type: "paragraph", content: [text(typed)] }] };
  const page = new DOMParser().parseFromString(
    String(marked.parse(letterSource(doc))),
    "text/html",
  );
  expect(page.body.querySelectorAll("p").length).toBe(1);
  expect(page.body.querySelector("p > *:not(a)")).toBeNull();
  expect(page.body.textContent.replace(/\u00a0/g, " ").trim()).toBe(typed.trim());
  expect(reopened(letterSource(doc))).toBe(letterSource(doc));
});

const block = (type: string, ...content: object[]) => ({ type, content });
const link = (words: string, href: string) => ({
  type: "text",
  text: words,
  marks: [{ type: "link", attrs: { href } }],
});
const sentPage = (...content: object[]) =>
  new DOMParser().parseFromString(
    String(marked.parse(letterSource({ type: "doc", content }))),
    "text/html",
  ).body;

test("an inner list that starts empty, or at 2, leaves the line above it as it is", () => {
  const item = (...content: object[]) => block("listItem", ...content);
  const line = (words: string) => block("paragraph", text(words));
  const page = sentPage(
    block(
      "bulletList",
      item(line("one"), block("bulletList", item(block("paragraph")))),
      item(line("two"), { ...block("orderedList", item(line("inner"))), attrs: { start: 2 } }),
    ),
  );
  expect(page.querySelector("h1, h2")).toBeNull();
  expect(page.querySelectorAll("li li").length).toBe(2);
});

test("a link keeps its own words beside a word or an exclamation mark", () => {
  const page = sentPage(
    block(
      "paragraph",
      text("Ask"),
      link("noor@x.test", "mailto:noor@x.test"),
      text(" now!"),
      link("the plan", "https://x.test"),
    ),
  );
  expect(page.textContent.trim()).toBe("Asknoor@x.test now!the plan");
  expect([...page.querySelectorAll("a")].map((a) => a.textContent)).toEqual([
    "noor@x.test",
    "the plan",
  ]);
  expect(page.querySelector("img")).toBeNull();
});

test("two typed lines that look like a heading stay two lines", () => {
  const lines = [
    text("Sam"),
    { type: "hardBreak" },
    text("---"),
    { type: "hardBreak" },
    text("# x"),
  ];
  const source = letterSource({ type: "doc", content: [{ type: "paragraph", content: lines }] });
  expect(source).toBe("Sam  \n\\---  \n\\# x");
});
