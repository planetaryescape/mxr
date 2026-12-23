export interface Rankable {
  label: string;
  description?: string;
}

const words = (text: string): string[] => text.toLowerCase().match(/[\p{L}\p{N}]+/gu) ?? [];

function tokenScore(token: string, item: Rankable): number {
  const labelWords = words(item.label);
  if (labelWords.includes(token)) return 1;
  if (labelWords.some((word) => word.startsWith(token))) return 0.9;
  if (
    labelWords
      .map((word) => word[0])
      .join("")
      .startsWith(token) &&
    token.length > 1
  )
    return 0.7;
  if (token.length > 2 && item.label.toLowerCase().includes(token)) return 0.6;
  if (words(item.description ?? "").some((word) => word.startsWith(token))) return 0.3;
  return 0;
}

export function rankCommands<T extends Rankable>(items: readonly T[], query: string): T[] {
  const tokens = words(query);
  if (tokens.length === 0) return query.trim() ? [] : [...items];
  const typed = query.trim().toLowerCase();
  return items
    .map((item) => {
      const scores = tokens.map((token) => tokenScore(token, item));
      const total = scores.reduce((sum, score) => sum + score, 0);
      const starts = item.label.toLowerCase().startsWith(typed) ? 0.5 : 0;
      return { item, score: scores.includes(0) ? 0 : total + starts };
    })
    .filter(({ score }) => score > 0)
    .toSorted((a, b) => b.score - a.score)
    .map(({ item }) => item);
}
