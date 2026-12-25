const WIDEST_WRAP = 80;
const NARROWEST_WRAP = 60;
const KEEPS_ITS_OWN_LINE = /^(?:\s|[-*+•·>|#=_~]|\d+[.)]\s|https?:\/\/)/;
const ENDS_A_THOUGHT = /[.!?:;,)\]}>\\|]$/;
const COLUMNS = /\S {3,}\S|\t/;

function continues(line: string, next: string, width: number): boolean {
  if (!line || !next || line.length > WIDEST_WRAP) return false;
  if (KEEPS_ITS_OWN_LINE.test(next) || COLUMNS.test(line) || COLUMNS.test(next)) return false;
  const [word = ""] = next.split(" ", 1);
  if (line.length + 1 + word.length <= width) return false;
  return /^\p{Ll}/u.test(next) || !ENDS_A_THOUGHT.test(line);
}

export function joinWrappedLines(text: string): string {
  const lines = text.split(/\r?\n/).map((line) => line.trimEnd());
  const width = Math.max(
    0,
    ...lines.map((line) => line.length).filter((length) => length <= WIDEST_WRAP),
  );
  if (width < NARROWEST_WRAP) return text;
  let joined = lines[0] ?? "";
  for (let index = 1; index < lines.length; index += 1) {
    const next = lines[index] ?? "";
    joined += continues(lines[index - 1] ?? "", next, width) ? ` ${next}` : `\n${next}`;
  }
  return joined;
}
