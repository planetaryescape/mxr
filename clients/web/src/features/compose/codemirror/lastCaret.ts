import { splitTextRegion } from "../assist/textRegion";

let left = { text: "", caret: 0 };

export function rememberCaret(text: string, caret: number): void {
  left = { text: text.trimEnd(), caret };
}

export function caretFor(text: string): number {
  if (left.caret > 0 && text.trimEnd() === left.text) return Math.min(left.caret, text.length);
  const own = splitTextRegion(text);
  return own.text ? own.prefix.length + own.text.length : 0;
}
