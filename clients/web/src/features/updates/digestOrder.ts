import type { UpdateLine, UpdatesDigest } from "./api";

function keepOrder(before: readonly UpdateLine[], next: readonly UpdateLine[]): UpdateLine[] {
  const rank = new Map(before.map((line, index) => [line.id, index]));
  const known = next
    .filter((line) => rank.has(line.id))
    .toSorted((a, b) => rank.get(a.id)! - rank.get(b.id)!);
  return next.map((line) => (rank.has(line.id) ? known.shift()! : line));
}

export function keepDigestOrder(
  before: UpdatesDigest | undefined,
  next: UpdatesDigest,
): UpdatesDigest {
  if (!before || before.cut.at !== next.cut.at) return next;
  return {
    ...next,
    needs_a_look: keepOrder(before.needs_a_look, next.needs_a_look),
    changed: keepOrder(before.changed, next.changed),
    routine: keepOrder(before.routine, next.routine),
  };
}
