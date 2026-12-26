let textBeforeCaret = "";

export function rememberCaret(before: string): void {
  textBeforeCaret = before;
}

export function caretFor(text: string): number {
  return textBeforeCaret && text.startsWith(textBeforeCaret) ? textBeforeCaret.length : 0;
}
