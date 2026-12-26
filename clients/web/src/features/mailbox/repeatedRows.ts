import type { MessageGroupView, MessageRowView } from "./types";

export function joinRepeat(row: MessageRowView, repeat: MessageRowView): MessageRowView {
  const ids = [...new Set([...(row.message_ids ?? []), ...(repeat.message_ids ?? [])])];
  if (ids.length === (row.message_ids?.length ?? 0)) return row;
  return {
    ...row,
    message_ids: ids,
    message_count: Math.max(row.message_count ?? 0, ids.length),
    unread: row.unread || repeat.unread,
    starred_message_ids: [
      ...new Set([...(row.starred_message_ids ?? []), ...(repeat.starred_message_ids ?? [])]),
    ],
  };
}

export function mergeGroups(
  groups: readonly MessageGroupView[],
  keyOf: (row: MessageRowView) => string,
): MessageGroupView[] {
  const merged = new Map<string, MessageGroupView>();
  const held = new Map<string, { rows: MessageRowView[]; index: number }>();
  for (const group of groups) {
    for (const row of group.rows) {
      const key = keyOf(row);
      const first = held.get(key);
      if (first) {
        first.rows[first.index] = joinRepeat(first.rows[first.index]!, row);
        continue;
      }
      const target = merged.get(group.id) ?? { ...group, rows: [] };
      merged.set(group.id, target);
      held.set(key, { rows: target.rows, index: target.rows.length });
      target.rows.push(row);
    }
  }
  return [...merged.values()];
}
