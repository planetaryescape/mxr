import { frameWithSelection } from "@/features/thread/messageFrameFocus";

export interface SelectedText {
  text: string;
  rect: DOMRect;
  hasOwnMenu: boolean;
}

const LONGEST_SEARCH = 120;
const SEARCH_OPERATOR = /^(and|or|not|around)$/i;
const NOT_READING_TEXT = "input, textarea, [contenteditable=true], [role=dialog], [role=toolbar]";
export const OWN_SELECTION_MENU = "data-selection-menu";

export function readSelectedText(): SelectedText | null {
  return selectedInPage() ?? selectedInMessage();
}

export function searchForSelection(selected: string): string {
  const flat = selected.replaceAll('"', " ").replace(/\s+/g, " ").trim();
  if (!flat) return "";
  const text =
    flat.length > LONGEST_SEARCH
      ? flat.slice(0, flat.lastIndexOf(" ", LONGEST_SEARCH) + 1 || LONGEST_SEARCH).trim()
      : flat;
  const oneWord = /^[\p{L}\p{N}]+$/u.test(text) && !SEARCH_OPERATOR.test(text);
  return oneWord ? text : `"${text}"`;
}

const LETTERS_AT_END = /[\p{L}\p{N}]+$/u;
const LETTERS_AT_START = /^[\p{L}\p{N}]+/u;

function wholeWords(selected: string, range: Range): string {
  const { startContainer, startOffset, endContainer, endOffset } = range;
  const cutsFirst = startContainer.nodeType === Node.TEXT_NODE && LETTERS_AT_START.test(selected);
  const cutsLast = endContainer.nodeType === Node.TEXT_NODE && LETTERS_AT_END.test(selected);
  const before = cutsFirst ? startContainer.textContent?.slice(0, startOffset) : "";
  const after = cutsLast ? endContainer.textContent?.slice(endOffset) : "";
  const head = LETTERS_AT_END.exec(before ?? "")?.[0] ?? "";
  const tail = LETTERS_AT_START.exec(after ?? "")?.[0] ?? "";
  return `${head}${selected}${tail}`.trim();
}

function selectedInPage(): SelectedText | null {
  const selection = document.getSelection();
  if (!selection || selection.isCollapsed || selection.rangeCount === 0) return null;
  const range = selection.getRangeAt(0);
  const node = range.commonAncestorContainer;
  const element = node instanceof Element ? node : node.parentElement;
  if (!element || element.closest(NOT_READING_TEXT)) return null;
  const text = wholeWords(selection.toString(), range);
  if (!text) return null;
  return {
    text,
    rect: range.getBoundingClientRect(),
    hasOwnMenu: element.closest(`[${OWN_SELECTION_MENU}]`) !== null,
  };
}

function selectedInMessage(): SelectedText | null {
  const frame = frameWithSelection();
  const selection = frame?.contentDocument?.getSelection();
  if (!frame || !selection || selection.isCollapsed || selection.rangeCount === 0) return null;
  const range = selection.getRangeAt(0);
  const text = wholeWords(selection.toString(), range);
  if (!text) return null;
  const inside = range.getBoundingClientRect();
  const outside = frame.getBoundingClientRect();
  return {
    text,
    rect: new DOMRect(
      outside.left + inside.left,
      outside.top + inside.top,
      inside.width,
      inside.height,
    ),
    hasOwnMenu: false,
  };
}
