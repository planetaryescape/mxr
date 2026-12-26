import { formatDay } from "@/lib/format";

import type { ActivityEntry } from "./api";

export interface ActivityRun {
  entry: ActivityEntry;
  ids: number[];
}

export interface ActivityDay {
  label: string;
  runs: ActivityRun[];
}

function repeats(earlier: ActivityEntry, later: ActivityEntry): boolean {
  return (
    earlier.action === "thread.open" &&
    later.action === "thread.open" &&
    Boolean(earlier.target_id) &&
    earlier.target_id === later.target_id &&
    earlier.source === later.source &&
    !earlier.redacted &&
    !later.redacted
  );
}

export function groupByDay(entries: readonly ActivityEntry[], everyEntry: boolean): ActivityDay[] {
  const days: ActivityDay[] = [];
  for (const entry of entries) {
    const label = formatDay(new Date(entry.ts));
    let day = days.at(-1);
    if (day?.label !== label) {
      day = { label, runs: [] };
      days.push(day);
    }
    const run = day.runs.at(-1);
    if (!everyEntry && run && repeats(entry, run.entry)) run.ids.push(entry.id);
    else day.runs.push({ entry, ids: [entry.id] });
  }
  return days;
}

export function toggleAll(selected: ReadonlySet<number>, ids: readonly number[]): Set<number> {
  const next = new Set(selected);
  const add = !ids.every((id) => next.has(id));
  for (const id of ids) {
    if (add) next.add(id);
    else next.delete(id);
  }
  return next;
}
