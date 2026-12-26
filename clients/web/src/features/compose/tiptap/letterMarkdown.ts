import type { JSONContent } from "@tiptap/core";
import { marked, type Token, type Tokens } from "marked";

type Mark = NonNullable<JSONContent["marks"]>[number];

const LETTER_MARKDOWN = { gfm: true, breaks: false } as const;
const BARE_ADDRESS = /^(?:https?:\/\/|www\.)\S+$|^[^\s@]+@[^\s@]+$/i;
const WORD = /[\p{L}\p{N}]/u;

export function letterDoc(source: string): JSONContent {
  const content = blocks(marked.lexer(source, LETTER_MARKDOWN));
  return { type: "doc", content: content.length > 0 ? content : [{ type: "paragraph" }] };
}

export function letterSource(doc: JSONContent): string {
  return written(doc.content ?? []).replace(/\n+$/, "");
}

function blocks(tokens: readonly Token[]): JSONContent[] {
  const out: JSONContent[] = [];
  let gap = 0;
  let begun = false;
  for (const token of tokens) {
    if (token.type !== "space") {
      const empty = begun ? Math.floor((gap - 2) / 2) : Math.floor(gap / 2);
      for (let count = 0; count < empty; count += 1) out.push({ type: "paragraph" });
      out.push(block(token));
      begun = true;
      gap = 0;
    }
    gap += /\n*$/.exec(token.raw)?.[0].length ?? 0;
  }
  return out;
}

function block(token: Token): JSONContent {
  const raw = token.raw.replace(/\n+$/, "");
  if (isParagraph(token)) return paragraph(inline(token.tokens ?? [], []));
  if (isHeading(token) && raw.startsWith("#"))
    return { type: "heading", attrs: { level: token.depth }, content: inline(token.tokens, []) };
  if (isList(token) && !token.items.some((item) => item.task)) {
    const content = token.items.map((item) => ({
      type: "listItem",
      content: startsWithText(blocks(item.tokens)),
    }));
    return token.ordered
      ? { type: "orderedList", attrs: { start: Number(token.start) || 1 }, content }
      : { type: "bulletList", content };
  }
  if (isQuote(token)) return { type: "blockquote", content: startsWithText(blocks(token.tokens)) };
  if (isCode(token) && raw.startsWith("```"))
    return {
      type: "codeBlock",
      attrs: { language: token.lang || null },
      content: token.text ? [{ type: "text", text: token.text }] : [],
    };
  if (token.type === "hr") return { type: "horizontalRule" };
  return paragraph(lines(raw, []));
}

function startsWithText(content: JSONContent[]): JSONContent[] {
  return content[0]?.type === "paragraph" ? content : [{ type: "paragraph" }, ...content];
}

function paragraph(content: JSONContent[]): JSONContent {
  return content.length > 0 ? { type: "paragraph", content } : { type: "paragraph" };
}

function lines(text: string, marks: readonly Mark[]): JSONContent[] {
  const out: JSONContent[] = [];
  for (const [index, line] of text.split(/ *\n/).entries()) {
    if (index > 0) out.push({ type: "hardBreak", marks: [...marks] });
    if (line) out.push({ type: "text", text: line, marks: [...marks] });
  }
  return out;
}

function inline(tokens: readonly Token[], marks: readonly Mark[]): JSONContent[] {
  return tokens.flatMap((token) => {
    if (token.type === "br") return [{ type: "hardBreak", marks: [...marks] }];
    if (token.type === "escape" && /[[\]]/.test(token.raw)) return lines(token.raw.slice(1), marks);
    if (isLink(token) && token.raw.endsWith(")") && !token.title)
      return inline(token.tokens, [...marks, { type: "link", attrs: { href: token.href } }]);
    if (isMarked(token, "strong")) return inline(token.tokens, [...marks, { type: "bold" }]);
    if (isMarked(token, "em")) return inline(token.tokens, [...marks, { type: "italic" }]);
    if (isMarked(token, "del")) return inline(token.tokens, [...marks, { type: "strike" }]);
    if (isCodespan(token)) return lines(token.text, [...marks, { type: "code" }]);
    return lines(token.raw, marks);
  });
}

function isParagraph(token: Token): token is Tokens.Paragraph | Tokens.Text {
  return token.type === "paragraph" || token.type === "text";
}
function isHeading(token: Token): token is Tokens.Heading {
  return token.type === "heading";
}
function isList(token: Token): token is Tokens.List {
  return token.type === "list";
}
function isQuote(token: Token): token is Tokens.Blockquote {
  return token.type === "blockquote";
}
function isCode(token: Token): token is Tokens.Code {
  return token.type === "code";
}
function isLink(token: Token): token is Tokens.Link {
  return token.type === "link";
}
function isCodespan(token: Token): token is Tokens.Codespan {
  return token.type === "codespan";
}
function isMarked(token: Token, type: "strong" | "em" | "del"): token is Tokens.Strong {
  return token.type === type;
}

function written(content: readonly JSONContent[]): string {
  return content.map(writtenBlock).join("\n\n");
}

function writtenBlock(node: JSONContent): string {
  const content = node.content ?? [];
  switch (node.type) {
    case "heading":
      return `${"#".repeat(Number(node.attrs?.level ?? 1))} ${writtenInline(content)}`;
    case "bulletList":
      return content.map((item) => writtenItem(item, "- ")).join("\n");
    case "orderedList": {
      const start = Number(node.attrs?.start ?? 1);
      return content.map((item, index) => writtenItem(item, `${start + index}. `)).join("\n");
    }
    case "blockquote":
      return written(content)
        .split("\n")
        .map((line) => (line ? `> ${line}` : ">"))
        .join("\n");
    case "codeBlock": {
      const text = content.map((part) => part.text ?? "").join("");
      const fence = "`".repeat(Math.max(3, longestTicks(text) + 1));
      return `${fence}${String(node.attrs?.language ?? "")}\n${text}\n${fence}`;
    }
    case "horizontalRule":
      return "---";
    default:
      return writtenInline(content);
  }
}

function writtenItem(item: JSONContent, marker: string): string {
  const parts = item.content ?? [];
  const text = parts.reduce((before, part, index) => {
    const isInnerList = part.type === "bulletList" || part.type === "orderedList";
    return `${before}${index === 0 ? "" : isInnerList ? "\n" : "\n\n"}${writtenBlock(part)}`;
  }, "");
  const indent = " ".repeat(marker.length);
  return marker + text.replace(/\n(?=[^\n])/g, `\n${indent}`);
}

function longestTicks(text: string): number {
  return Math.max(0, ...(text.match(/`+/g) ?? []).map((ticks) => ticks.length));
}

function writtenInline(nodes: readonly JSONContent[]): string {
  const last = nodes.findLastIndex((node) => node.type !== "hardBreak");
  return run(nodes.slice(0, last + 1), "", "");
}

function run(nodes: readonly JSONContent[], before: string, after: string): string {
  let out = "";
  for (let at = 0; at < nodes.length; ) {
    const node = nodes[at]!;
    const [mark, length] = longestMark(nodes, at);
    if (!mark) {
      out = node.type === "hardBreak" ? `${out.trimEnd()}  \n` : out + (node.text ?? "");
      at += 1;
      continue;
    }
    const inside = nodes.slice(at, at + length).map(({ type, text, marks }) => ({
      type,
      text,
      marks: marks?.filter((other) => !sameMark(other, mark)),
    }));
    at += length;
    out += wrapped(mark, inside, out.at(-1) ?? before, nodes[at]?.text?.[0] ?? after);
  }
  return out;
}

function longestMark(nodes: readonly JSONContent[], at: number): [Mark | null, number] {
  let best: [Mark | null, number] = [null, 0];
  for (const mark of nodes[at]?.marks ?? []) {
    let end = at;
    while (nodes[end]?.marks?.some((other) => sameMark(other, mark))) end += 1;
    const length = end - at;
    if (length > best[1] || (length === best[1] && mark.type !== "code")) best = [mark, length];
  }
  return best;
}

function sameMark(one: Mark, other: Mark): boolean {
  return one.type === other.type && one.attrs?.href === other.attrs?.href;
}

function wrapped(mark: Mark, nodes: readonly JSONContent[], before: string, after: string): string {
  if (mark.type === "code") {
    const text = nodes.map((node) => node.text ?? " ").join("");
    const ticks = "`".repeat(longestTicks(text) + 1);
    const pad = /^`|`$/.test(text) ? " " : "";
    return `${ticks}${pad}${text}${pad}${ticks}`;
  }
  const inner = run(nodes, "", "");
  if (mark.type === "link") return link(String(mark.attrs?.href ?? ""), inner);
  const [, lead = "", text = "", trail = ""] = unmarkedEnds(before, after).exec(inner) ?? [];
  if (!text) return inner;
  const besideWord = (!lead && WORD.test(before)) || (!trail && WORD.test(after));
  const sign = mark.type === "bold" ? "**" : mark.type === "strike" ? "~~" : besideWord ? "*" : "_";
  return `${lead}${sign}${text}${sign}${trail}`;
}

function unmarkedEnds(before: string, after: string): RegExp {
  const outside = (beside: string) => (WORD.test(beside) ? "[^\\p{L}\\p{N}*_~`()[\\]]*" : "\\s*");
  return new RegExp(`^(${outside(before)})([\\s\\S]*?)(${outside(after)})$`, "u");
}

function link(href: string, text: string): string {
  if (
    BARE_ADDRESS.test(text) &&
    (href === text || href.replace(/^(?:mailto:|https?:\/\/)/, "") === text)
  )
    return text;
  const address = href.replace(/[()\s<>]/g, (part) => `%${part.charCodeAt(0).toString(16)}`);
  return `[${text.replace(/[[\]]/g, "\\$&")}](${address})`;
}
