/* @vitest-environment jsdom */

import { getSchema } from "@tiptap/core";
import StarterKit from "@tiptap/starter-kit";
import { marked } from "marked";
import { expect, test } from "vitest";

import { ForwardedOriginal, Letter } from "./forwardedOriginal";
import { AsWritten, letterDoc, letterSource } from "./letterMarkdown";

const schema = getSchema([
  StarterKit.configure({ document: false }),
  Letter,
  ForwardedOriginal,
  AsWritten,
]);

function reopened(source: string, forwards = false) {
  const doc = schema.nodeFromJSON(letterDoc(source, forwards));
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
  "5 * 3 * 2 = 30, snake_case_name, R&D, 1 < 2 and &#0042;stars&#0042;",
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
  ["\\*stars\\* here", "&#0042;stars* here"],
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

const sentHtml = (source: string) => String(marked.parse(source.replaceAll("&#0038;", "&amp;")));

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
  "<!--",
  "<pre",
  "a *b* https://ci.x.test/_next/a[1]?q=*b",
  "*https://x.test/a_b* and _https://x.test/c*d_",
  "*sam*@x.test and 4*5*3",
  "Sam <sam@x.test>",
  "_https://people.example/~alex/plan.pdf_ costs 4*5*3",
  "Rooms ~~50 to ~~60, see https://en.example/wiki/Bath_(Somerset)",
  "Ask first_last@x.test about *this* and _that_",
  "C:\\_work\\*.txt and *more*",
  "Use https://api.x.test/users/<id> to fetch one",
  "GET https://api.x.test/a_b_/<id>/orders?from=<date>&n=5 or https://x.test/a_b_",
  "Call www.x.test/<name> now",
  "HTTPS://X.test/<id>*2*",
])("typed text is sent as it looks: %j", (typed) => {
  const doc = { type: "doc", content: [{ type: "paragraph", content: [text(typed)] }] };
  const page = new DOMParser().parseFromString(sentHtml(letterSource(doc)), "text/html");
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
  new DOMParser().parseFromString(sentHtml(letterSource({ type: "doc", content })), "text/html")
    .body;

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
  expect(source).toBe("Sam  \n&#0045;--  \n&#0035; x");
});

test.each(["<!--", "<pre", "<script", "<div"])(
  "a line with only %s keeps the lines after it",
  (line) => {
    const page = sentPage(block("paragraph", text(line)), block("paragraph", text("See you.")));
    expect([...page.querySelectorAll("p")].map((p) => p.textContent)).toEqual([line, "See you."]);
  },
);

test.each([
  ["Hall <4*5*3> metres", "Hall &#0060;4&#0042;5&#0042;3> metres"],
  ["a<-b*c*d->e", "a<-b&#0042;c&#0042;d->e"],
  ["<name_of_file_x>", "<name_of_file_x>"],
])("signs between < and > are written so that the email shows them: %s", (typed, source) => {
  expect(letterSource({ type: "doc", content: [block("paragraph", text(typed))] })).toBe(source);
  expect(reopened(source)).toBe(source);
});

test("a web address with no scheme keeps the target of its link", () => {
  const page = sentPage(block("paragraph", link("www.x.test/plan", "https://www.x.test/plan")));
  expect(page.querySelector("a")?.getAttribute("href")).toBe("https://www.x.test/plan");
  expect(page.textContent.trim()).toBe("www.x.test/plan");
});

test("a list that starts at 0 keeps its numbers", () => {
  expect(reopened("0. zero\n1. one")).toBe("0. zero\n1. one");
});

test.each(["a", "<"])("a very long run of %s is written at once", (sign) => {
  const words = `${sign.repeat(60_000)} <Name>`;
  const from = performance.now();
  letterSource({ type: "doc", content: [block("paragraph", text(words))] });
  expect(performance.now() - from).toBeLessThan(1500);
});

test("an address between < and > stays a link that ends before the >", () => {
  const typed = "Join <https://zoom.test/j/1?pwd=a_b> *now*, <team>";
  const page = sentPage(block("paragraph", text(typed)));
  expect(page.querySelector("a")?.getAttribute("href")).toBe("https://zoom.test/j/1?pwd=a_b");
  expect(page.textContent.trim()).toBe("Join https://zoom.test/j/1?pwd=a_b *now*, <team>");
});

test("a bold word in brackets directly after an address keeps its words", () => {
  const page = sentPage(block("paragraph", text("See https://x.test/a/"), text("<id>", "bold")));
  expect(page.textContent.trim()).toBe("See https://x.test/a/<id>");
});

test("a web address is written as it was typed, also beside signs that need care", () => {
  const typed = "Rooms 4*5*3, https://people.example/~alex/a_b_(c).pdf and *you*";
  const source = letterSource({ type: "doc", content: [block("paragraph", text(typed))] });
  expect(source).toContain("https://people.example/~alex/a_b_(c).pdf");
  expect(source).not.toContain("\\");
});

test.each([
  "Allow https://*.x.io/* in the settings",
  "Use https://a.b/*, https://c.d/* and *.e.f",
  "The rule is https://*.shop.example/*/cart, thanks",
  "Both https://x.io/~me~ and www.x.io/_all_ with 4*5*3",
])("a web address with signs of its own keeps them: %s", (typed) => {
  expect(sentPage(block("paragraph", text(typed))).textContent.trim()).toBe(typed);
  const source = letterSource({ type: "doc", content: [block("paragraph", text(typed))] });
  expect(reopened(source)).toBe(source);
});

test("an address without signs stays a link beside an address that has them", () => {
  const page = sentPage(
    block("paragraph", text("From https://*.x.io/* to https://good.example/a")),
  );
  const links = [...page.querySelectorAll("a")].map((found) => found.getAttribute("href"));
  expect(links).toEqual(["https://good.example/a"]);
  expect(page.textContent.trim()).toBe("From https://*.x.io/* to https://good.example/a");
});

const ORIGINAL =
  "---------- Forwarded message ----------\nFrom: Sam <sam@x.test>\nTo: me@x.test\n\n\n\n* one\n1) two *stars* <https://x.test>\n\n---------- Forwarded message ----------\nFrom: Noor\n    an old one\n";

test.each([
  [ORIGINAL, ORIGINAL],
  [`FYI **Pat**\n\n${ORIGINAL}`, `FYI **Pat**\n\n${ORIGINAL}`],
  [`-- \nAlex\n\n${ORIGINAL}`, `--  \nAlex\n\n${ORIGINAL}`],
  [`FYI${ORIGINAL}`, `FYI\n\n${ORIGINAL}`],
])("a forward keeps every character of the original: %j", (source, saved) => {
  expect(reopened(source, true)).toBe(saved);
  expect(reopened(saved, true)).toBe(saved);
});
