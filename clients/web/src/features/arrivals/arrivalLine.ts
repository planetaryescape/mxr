import { formatClock } from "@/lib/format";
import { inReaderClock } from "@/lib/readerClock";

import type { ArrivalBucket, ArrivalCount, Arrivals } from "./types";

export type LinePart = { at: number } & ({ text: string } | { count: ArrivalCount });

export function lineParts(line: string, counts: readonly ArrivalCount[]): LinePart[] {
  const parts: LinePart[] = [];
  let from = 0;
  for (const count of counts) {
    const at = line.indexOf(count.label, from);
    if (at < 0) continue;
    if (at > from) parts.push({ at: from, text: line.slice(from, at) });
    parts.push({ at, count });
    from = at + count.label.length;
  }
  if (from < line.length) parts.push({ at: from, text: line.slice(from) });
  return parts;
}

export function linkedCounts(arrivals: Arrivals): ArrivalCount[] {
  return [...arrivals.counts, ...(arrivals.also ?? [])];
}

export interface CountLink {
  bucket: ArrivalBucket;
  since: string;
  until: string;
}

export function countLink(arrivals: Arrivals, count: ArrivalCount): CountLink {
  return { bucket: count.bucket, since: arrivals.since, until: arrivals.until };
}

export function shownLine(arrivals: Arrivals, nowWaiting: boolean): string {
  const line = !nowWaiting && arrivals.clear_line ? arrivals.clear_line : arrivals.line;
  return inReaderClock(line, arrivals.clock_times);
}

export function sinceLine(arrivals: Arrivals): string {
  return `since ${inReaderClock(arrivals.since_label, arrivals.clock_times)}`;
}

const BUCKET_NAMES = {
  messages: "Messages",
  todo: "Todos",
  updates: "Notices",
  reading: "Newsletters",
  archive: "Records",
  screened_out: "Screened out",
  spam: "Spam",
  trash: "Trash",
  sorting: "Still sorting",
} as const satisfies Record<ArrivalBucket, string>;

export function bucketName(bucket: ArrivalBucket): string {
  return BUCKET_NAMES[bucket];
}

export function listTitle(
  total: number,
  bucket: ArrivalBucket | undefined,
  since?: string,
): string {
  const emails = total === 1 ? "1 email" : `${total} emails`;
  const where = bucket ? ` in ${bucketName(bucket)}` : "";
  return since ? `${emails}${where} reached mxr since ${clock(since)}` : `${emails}${where}`;
}

function clock(iso: string): string {
  const at = new Date(iso);
  return Number.isNaN(at.getTime()) ? iso : formatClock(at);
}
