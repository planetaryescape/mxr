export function holdPlace<T>(
  items: readonly T[],
  before: readonly T[],
  keyOf: (item: T) => string,
  keep: (item: T) => boolean,
): readonly T[] {
  const present = new Set(items.map(keyOf));
  const missing = before.filter((item) => !present.has(keyOf(item)) && keep(item));
  if (missing.length === 0) return items;
  const held = [...items];
  const positionOf = (item: T) => held.findIndex((other) => keyOf(other) === keyOf(item));
  for (const item of missing) {
    const at = before.indexOf(item);
    const previous = before.slice(0, at).findLast((other) => positionOf(other) >= 0);
    const next = before.slice(at + 1).find((other) => positionOf(other) >= 0);
    held.splice(previous ? positionOf(previous) + 1 : next ? positionOf(next) : 0, 0, item);
  }
  return held;
}
