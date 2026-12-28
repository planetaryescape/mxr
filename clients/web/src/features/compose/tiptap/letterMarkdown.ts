import { Mark as MarkType, type JSONContent } from "@tiptap/react";
import { marked, type Token, type Tokens } from "marked";

import { originalOf, splitOriginal } from "./forwardedOriginal";

export const AsWritten = MarkType.create({
  name: "asWritten",
  inclusive: false,
  parseHTML: () => [{ tag: "span[data-as-written]" }],
  renderHTML: () => ["span", { "data-as-written": "" }, 0],
});

type Mark = NonNullable<JSONContent["marks"]>[number];

const LETTER_MARKDOWN = { gfm: true, breaks: false } as const;
const BARE_ADDRESS = /^(?:https?:\/\/|www\.)\S+$|^[^\s@]+@[^\s@]+$/i;
const WORD = /[\p{L}\p{N}]/u;
const FOLLOWS_TEXT = /^(?:-|1\.) +\S/;
const AS_WRITTEN: Mark = { type: "asWritten" };
const ENTITY = /&(?:#\d+|#x[\da-f]+|[a-z][\da-z]*);/gi;
const BRACKETED_ADDRESS = /^<https?:\/\/[^\s<>]+>$/i;
const WEB_ADDRESS = /<https?:\/\/[^\s<>]+>|(?<![\p{L}\p{N}])(?:https?:\/\/|www\.)[^\s<]+/giu;
const ADDRESS = new RegExp(`${WEB_ADDRESS.source}|(?<![^\\s@<])[^\\s@<]+@[^\\s@]+`, "giu");
const FORMATTING_SIGN = /[*_~`]/;
const SIGN_IN_BRACKETS = /<[^<>]*[*_~`][^<>]*>/;
const INLINE_SIGNS =
  /\\(?=[!-/:-@[-`{-~]|$)|(?<=\S)\*|\*(?=\S)|(?<![\p{L}\p{N}])_|_(?![\p{L}\p{N}])|<(?=[\w/!?])|[[\]`~]|!$|&(?=#?[\da-z]+;)|(?<=\bhttps?):(?=\/\/)|(?<=\bwww)\./giu;

export function letterDoc(source: string, forwards = false): JSONContent {
  const { note, original } = forwards ? splitOriginal(source) : { note: source, original: [] };
  const content = blocks(marked.lexer(note, LETTER_MARKDOWN));
  const own = content.length > 0 ? content : [{ type: "paragraph" }];
  return { type: "doc", content: [...own, ...original] };
}

export function letterSource(doc: JSONContent): string {
  const original = originalOf(doc);
  const own = original ? doc.content?.slice(0, -1) : doc.content;
  const note = written(own ?? []).replace(/\n+$/, "");
  return note && original ? `${note}\n\n${original}` : note || original;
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
      ? { type: "orderedList", attrs: { start: Number(token.start) }, content }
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
  return paragraph(lines(raw, [AS_WRITTEN]));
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
    if (token.type === "escape") return lines(token.raw.slice(1), marks);
    if (token.type === "text") return lines(token.raw.replace(ENTITY, characterOf), marks);
    if (isMarked(token, "strong")) return inline(token.tokens, [...marks, { type: "bold" }]);
    if (isMarked(token, "em")) return inline(token.tokens, [...marks, { type: "italic" }]);
    if (isMarked(token, "del")) return inline(token.tokens, [...marks, { type: "strike" }]);
    if (isCodespan(token)) return lines(token.text, [...marks, { type: "code" }]);
    if (isLink(token) && !token.raw.startsWith("<")) {
      if (!token.raw.startsWith("[")) return lines(token.raw, marks);
      if (token.raw.endsWith(")") && !token.title)
        return inline(token.tokens, [...marks, { type: "link", attrs: { href: token.href } }]);
    }
    if (BRACKETED_ADDRESS.test(token.raw)) return lines(token.raw, marks);
    return lines(token.raw, [...marks, AS_WRITTEN]);
  });
}

function characterOf(entity: string): string {
  return new DOMParser().parseFromString(entity, "text/html").body.textContent ?? entity;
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

const TASK_PREFIX = /^\[[ xX]\](?:\s|$)/;

function written(content: readonly JSONContent[]): string {
  let orderedDelimiter: "." | ")" = ".";
  let bulletMarker: "-" | "*" = "-";
  let previousType: string | undefined;
  return content
    .map((node) => {
      if (node.type === "orderedList") {
        orderedDelimiter =
          previousType === "orderedList" ? (orderedDelimiter === "." ? ")" : ".") : ".";
        previousType = node.type;
        return writtenBlock(node, orderedDelimiter, bulletMarker);
      }
      if (node.type === "bulletList") {
        bulletMarker = previousType === "bulletList" ? (bulletMarker === "-" ? "*" : "-") : "-";
        previousType = node.type;
        return writtenBlock(node, orderedDelimiter, bulletMarker);
      }
      previousType = node.type;
      return writtenBlock(node, ".", "-");
    })
    .join("\n\n");
}

function writtenBlock(
  node: JSONContent,
  orderedDelimiter: "." | ")" = ".",
  bulletMarker: "-" | "*" = "-",
): string {
  const content = node.content ?? [];
  switch (node.type) {
    case "heading":
      return checked(content, "heading", `${"#".repeat(Number(node.attrs?.level ?? 1))} `);
    case "bulletList":
      return content.map((item) => writtenItem(item, `${bulletMarker} `)).join("\n");
    case "orderedList": {
      const start = Number(node.attrs?.start ?? 1);
      return content
        .map((item, index) => writtenItem(item, `${start + index}${orderedDelimiter} `))
        .join("\n");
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
      return content.length > 0 ? checked(content, "paragraph", "") : "";
  }
}

function checked(nodes: readonly JSONContent[], type: string, opening: string): string {
  const sources: string[] = [];
  const reads = (source: string, guarded: readonly JSONContent[]) =>
    readsAs(nodes, type, source) &&
    (!SIGN_IN_BRACKETS.test(typedText(guarded)) ||
      readsAs(nodes, type, opening + writtenInline(withoutBrackets(guarded))));
  for (const guard of [
    asTyped,
    guardLineStarts,
    guardSigns,
    guardMoreSigns,
    guardSignedAddresses,
    guardEverySign,
  ]) {
    const guarded = guard(nodes);
    const source = opening + writtenInline(guarded);
    if (reads(source, guarded)) return source;
    sources.push(source);
  }
  const words = withoutMarks(nodes);
  return (
    sources.find((source) => readsAs(words, type, source, withoutMarks)) ??
    opening + writtenInline(guardEverySign(words))
  );
}

function readsAs(
  nodes: readonly JSONContent[],
  type: string,
  source: string,
  compare = asTyped,
): boolean {
  const [read, ...more] = blocks(marked.lexer(`${source}\n`, LETTER_MARKDOWN));
  if (more.length > 0 || read?.type !== type) return false;
  return shown(compare(read.content ?? [])) === shown(nodes);
}

function typedText(nodes: readonly JSONContent[]): string {
  return nodes.map((node) => (isLiteral(node) ? "" : (node.text ?? "\n"))).join("");
}

function withoutBrackets(nodes: readonly JSONContent[]): readonly JSONContent[] {
  return nodes.map((node) =>
    isLiteral(node) ? node : { ...node, text: node.text?.replace(/</g, named) },
  );
}

function withoutMarks(nodes: readonly JSONContent[]): readonly JSONContent[] {
  return nodes.map(({ type, text, marks }) => ({
    type,
    text,
    marks: marks?.filter((mark) => mark.type === AS_WRITTEN.type),
  }));
}

function shown(nodes: readonly JSONContent[]): string {
  let style = "";
  const out = nodes.map((node) => {
    if (node.type === "hardBreak") return "\n";
    const text = node.text ?? "";
    const marks = (node.marks ?? [])
      .filter((mark) => mark.type !== "link" || !isBare(hrefOf(mark), text))
      .map((mark) => `${mark.type} ${encoded(hrefOf(mark))}`)
      .toSorted()
      .join();
    return text.replace(isLiteral(node) ? /\S+/g : /[\p{L}\p{N}]+/gu, (word) => {
      const change = marks === style ? "" : `{${marks}}`;
      style = marks;
      return change + word;
    });
  });
  return out
    .join("")
    .replace(/\u00a0/g, " ")
    .replace(/ *\n */g, "\n")
    .trim();
}

function asTyped(nodes: readonly JSONContent[]): readonly JSONContent[] {
  return nodes;
}

function guardLineStarts(nodes: readonly JSONContent[]): readonly JSONContent[] {
  return nodes.map((node, index) => {
    const startsLine = index === 0 || nodes[index - 1]?.type === "hardBreak";
    if (!startsLine || !node.text || isLiteral(node)) return node;
    const text = node.text
      .replace(/^(\s*)([#>+*\-=|])/, (_, space: string, sign: string) => space + named(sign))
      .replace(/^(\s*\d+)([.)])/, (_, number: string, sign: string) => number + named(sign))
      .replace(/^(?: {4,}| *\t)\s*/, (space) => "\u00a0".repeat(space.length));
    return { type: node.type, marks: node.marks, text };
  });
}

function guardSigns(nodes: readonly JSONContent[]): readonly JSONContent[] {
  return guardAllBut(ADDRESS, nodes);
}

function guardMoreSigns(nodes: readonly JSONContent[]): readonly JSONContent[] {
  return guardAllBut(WEB_ADDRESS, nodes);
}

function guardSignedAddresses(nodes: readonly JSONContent[]): readonly JSONContent[] {
  return guardAllBut(WEB_ADDRESS, nodes, (address) => !FORMATTING_SIGN.test(address));
}

function guardEverySign(nodes: readonly JSONContent[]): readonly JSONContent[] {
  return guardAllBut(WEB_ADDRESS, nodes, () => false);
}

function guardAllBut(
  address: RegExp,
  nodes: readonly JSONContent[],
  keeps: (address: string) => boolean = () => true,
): readonly JSONContent[] {
  return guardLineStarts(
    nodes.map((node, index) => {
      if (!node.text || isLiteral(node)) return node;
      const beyond = node.text + (nodes[index + 1]?.text ?? "");
      const kept = [...node.text.matchAll(address)]
        .filter(([found]) => keeps(found))
        .map(({ index: from, 0: found }) => [from, from + found.length] as const)
        .filter(([, to]) => beyond[to] !== "<");
      const text = node.text.replace(INLINE_SIGNS, (sign, at: number) =>
        kept.some(([from, to]) => at >= from && at < to) ? sign : named(sign),
      );
      return { type: node.type, marks: node.marks, text };
    }),
  );
}

function named(sign: string): string {
  return `&#${String(sign.charCodeAt(0)).padStart(4, "0")};`;
}

function isLiteral(node: JSONContent): boolean {
  return node.marks?.some((mark) => mark.type === "code" || mark.type === "asWritten") ?? false;
}

function writtenItem(item: JSONContent, marker: string): string {
  const parts = item.content ?? [];
  const text = parts.reduce((before, part, index) => {
    let source = writtenBlock(part);
    if (index === 0 && part.type === "paragraph" && TASK_PREFIX.test(source)) {
      source = `${named("[")}${source.slice(1)}`;
    }
    const isInnerList = part.type === "bulletList" || part.type === "orderedList";
    const gap = isInnerList && FOLLOWS_TEXT.test(source) ? "\n" : "\n\n";
    return `${before}${index === 0 ? "" : gap}${source}`;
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
      if (node.type !== "hardBreak") out += node.text ?? "";
      else out = `${out.trimEnd()}${isLiteral(node) ? "" : "  "}\n`;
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
    if (mark.type === "asWritten") continue;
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
  if (mark.type === "link") return link(hrefOf(mark), inner, before);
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

function hrefOf(mark: Mark): string {
  return String(mark.attrs?.href ?? "");
}

function isBare(href: string, text: string): boolean {
  return BARE_ADDRESS.test(text) && [text, `http://${text}`, `mailto:${text}`].includes(href);
}

function encoded(href: string): string {
  return href.replace(/[()\s<>]/g, (part) => `%${part.charCodeAt(0).toString(16)}`);
}

function link(href: string, text: string, before: string): string {
  return isBare(href, text) && !WORD.test(before) ? text : `[${text}](${encoded(href)})`;
}
