import type { InfiniteData, QueryClient } from "@tanstack/react-query";

import { joinRepeat } from "./repeatedRows";
import type { MailboxResponse, MessageGroupView, MessageRowView } from "./types";

export type ListMode = "threads" | "messages";

export interface MailboxPage extends MailboxResponse {
  read?: number;
  before?: MessageGroupView[];
  after?: MessageGroupView[];
}

export type RowKeys = readonly string[];

interface Entry {
  key: string;
  row: MessageRowView;
  group: MessageGroupView;
  page: number;
}

const VIEW_MARGIN_ROWS = 50;
const WHOLE_LIST_PAGES = 4;
const MUST_READ = -1;

export function rowKeyIn(mode: ListMode, row: MessageRowView): string {
  return mode === "threads" ? row.thread_id || row.id : row.id;
}

function readOf(page: MailboxPage): number {
  return page.read ?? 0;
}

function latestRead(pages: readonly MailboxPage[]): number {
  return Math.max(0, ...pages.map(readOf));
}

function apart(a: MailboxPage | undefined, b: MailboxPage | undefined): boolean {
  return a !== undefined && b !== undefined && readOf(a) !== readOf(b);
}

function listEntries(pages: readonly MailboxPage[], mode: ListMode): Entry[] {
  const holder = new Map<string, number>();
  const joined = new Map<string, MessageRowView>();
  pages.forEach((page, index) => {
    for (const group of page.mailbox.groups) {
      for (const row of group.rows) {
        const key = rowKeyIn(mode, row);
        const held = holder.get(key);
        const known = joined.get(key);
        if (held === undefined || !known || readOf(pages[held]!) < readOf(page)) {
          holder.set(key, index);
          joined.set(key, row);
        } else if (readOf(pages[held]!) === readOf(page)) {
          joined.set(key, joinRepeat(known, row));
        }
      }
    }
  });
  const seen = new Set<string>();
  const entries: Entry[] = [];
  pages.forEach((page, index) => {
    const take = (groups: readonly MessageGroupView[] | undefined, carried: boolean) => {
      for (const group of groups ?? []) {
        for (const row of group.rows) {
          const key = rowKeyIn(mode, row);
          if (seen.has(key) || (carried ? holder.has(key) : holder.get(key) !== index)) continue;
          seen.add(key);
          entries.push({ key, row: joined.get(key) ?? row, group, page: index });
        }
      }
    };
    if (apart(pages[index - 1], page)) take(page.before, true);
    take(page.mailbox.groups, false);
    if (apart(page, pages[index + 1])) take(page.after, true);
  });
  return entries;
}

function toGroups(entries: readonly Entry[]): MessageGroupView[] {
  const groups = new Map<string, MessageGroupView>();
  for (const { row, group } of entries) {
    const held = groups.get(group.id);
    if (held) held.rows.push(row);
    else groups.set(group.id, { ...group, rows: [row] });
  }
  return [...groups.values()];
}

export function mergeMailboxPages(
  pages: readonly MailboxPage[],
  mode: ListMode,
): MailboxResponse | undefined {
  const last = pages.at(-1);
  if (!last) return undefined;
  const latest = latestRead(pages);
  const newest = pages.find((page) => readOf(page) === latest) ?? last;
  return {
    shell: newest.shell,
    sidebar: newest.sidebar,
    mailbox: {
      ...newest.mailbox,
      has_more: last.mailbox.has_more,
      next_offset: last.mailbox.next_offset,
      groups: toGroups(listEntries(pages, mode)),
      degraded: pages.find((page) => readOf(page) === latest && page.mailbox.degraded)?.mailbox
        .degraded,
    },
  };
}

function pagesInView(
  pages: readonly MailboxPage[],
  mode: ListMode,
  view: RowKeys,
): ReadonlySet<number> {
  if (pages.length <= WHOLE_LIST_PAGES) return new Set(pages.keys());
  const entries = listEntries(pages, mode);
  const shown = new Set(view);
  const near = new Set<number>();
  entries.forEach((entry, index) => {
    if (!shown.has(entry.key)) return;
    for (const at of [index - VIEW_MARGIN_ROWS, index, index + VIEW_MARGIN_ROWS]) {
      near.add(entries[Math.max(0, Math.min(at, entries.length - 1))]!.page);
    }
  });
  return near.size > 0 ? near : new Set([0]);
}

export function hasOldPageInView(
  pages: readonly MailboxPage[],
  mode: ListMode,
  view: RowKeys,
): boolean {
  const latest = latestRead(pages);
  if (pages.every((page) => readOf(page) === latest)) return false;
  return [...pagesInView(pages, mode, view)].some((index) => readOf(pages[index]!) !== latest);
}

export function isLastPageOld(pages: readonly MailboxPage[]): boolean {
  const last = pages.at(-1);
  return last !== undefined && readOf(last) !== latestRead(pages);
}

function filterRows(
  groups: readonly MessageGroupView[] | undefined,
  keep: (row: MessageRowView) => boolean,
): MessageGroupView[] {
  return (groups ?? [])
    .map((group) => Object.assign({}, group, { rows: group.rows.filter(keep) }))
    .filter((group) => group.rows.length > 0);
}

function dropSettledCarries(pages: readonly MailboxPage[]): MailboxPage[] {
  return pages.map((page, index) => ({
    ...page,
    before: apart(pages[index - 1], page) ? page.before : undefined,
    after: apart(page, pages[index + 1]) ? page.after : undefined,
  }));
}

interface Run {
  start: number;
  end: number;
  from: number;
  to: number;
}

function placeRun(
  old: readonly Entry[],
  positions: ReadonlyMap<string, number>,
  pages: readonly MailboxPage[],
  start: number,
  end: number,
  mode: ListMode,
): Run | null {
  const rows = pages
    .slice(start, end + 1)
    .flatMap((page) => page.mailbox.groups.flatMap((group) => group.rows));
  const known = rows.flatMap((row) => positions.get(rowKeyIn(mode, row)) ?? []);
  if (known.length === 0) {
    return old.some((entry) => entry.page < start || entry.page > end)
      ? null
      : { start, end, from: 0, to: old.length };
  }
  const middle = known.toSorted((a, b) => a - b)[Math.floor(known.length / 2)]!;
  return {
    start,
    end,
    from: known.find((at) => at <= middle)!,
    to: known.findLast((at) => at >= middle)!,
  };
}

function joinPages(
  oldPages: readonly MailboxPage[],
  pages: readonly MailboxPage[],
  fresh: ReadonlySet<number>,
  mode: ListMode,
): MailboxPage[] | null {
  const old = listEntries(oldPages, mode);
  const positions = new Map(old.map((entry, index) => [entry.key, index]));
  const runs: Run[] = [];
  for (let start = 0; start < pages.length; start += 1) {
    if (!fresh.has(start)) continue;
    let end = start;
    while (fresh.has(end + 1)) end += 1;
    const run = placeRun(old, positions, pages, start, end, mode);
    if (!run) return null;
    runs.push(run);
    start = end;
  }
  return pages.map((page, index) => {
    const run = runs.find(({ start, end }) => index >= start && index <= end);
    if (run) {
      const mine = old.filter((entry) => entry.page >= run.start && entry.page <= run.end);
      const at = (entry: Entry) => positions.get(entry.key)!;
      return {
        ...page,
        before:
          index === run.start ? toGroups(mine.filter((entry) => at(entry) < run.from)) : undefined,
        after: index === run.end ? toGroups(mine.filter((entry) => at(entry) > run.to)) : undefined,
      };
    }
    const above = Math.max(-1, ...runs.filter(({ end }) => end < index).map(({ to }) => to));
    const below = Math.min(
      old.length,
      ...runs.filter(({ start }) => start > index).map(({ from }) => from),
    );
    const latest = readOf(page) === latestRead(pages);
    if (latest || (above === -1 && below === old.length)) return page;
    const keep = (row: MessageRowView) => {
      const at = positions.get(rowKeyIn(mode, row));
      return at !== undefined && at > above && at < below;
    };
    return {
      ...page,
      mailbox: { ...page.mailbox, groups: filterRows(page.mailbox.groups, keep) },
      before: filterRows(page.before, keep),
      after: filterRows(page.after, keep),
    };
  });
}

export interface PageReload {
  pages: readonly MailboxPage[];
  mode: ListMode;
  view: RowKeys;
  changed: boolean;
  toEnd?: boolean;
  readPage: (offset: number) => Promise<MailboxResponse>;
}

export async function reloadPages({
  pages: loaded,
  mode,
  view,
  changed,
  toEnd = false,
  readPage,
}: PageReload): Promise<MailboxPage[]> {
  const pages = dropSettledCarries(loaded);
  const catchingUp = !changed && (toEnd || hasOldPageInView(pages, mode, view));
  const read = latestRead(pages) + (catchingUp ? 0 : 1);
  const wanted = new Set(
    [...(toEnd ? pages.keys() : pagesInView(pages, mode, view))].filter(
      (index) => !catchingUp || readOf(pages[index]!) !== read,
    ),
  );
  pages.forEach((page, index) => {
    if (page.read === MUST_READ) wanted.add(index);
  });
  const readThese = async (
    indexes: ReadonlySet<number>,
    at: number,
    before: readonly MailboxPage[] = [],
    offset: number | null | undefined = 0,
  ): Promise<MailboxPage[]> => {
    const current = pages[before.length];
    if (!current || typeof offset !== "number") return [...before];
    const page: MailboxPage = indexes.has(before.length)
      ? { ...(await readPage(offset)), read: at }
      : current;
    const nextOffset = page.mailbox.has_more ? page.mailbox.next_offset : undefined;
    return readThese(indexes, at, [...before, page], nextOffset);
  };
  const joined = joinPages(pages, await readThese(wanted, read), wanted, mode);
  if (joined) return joined;
  return readThese(new Set(pages.keys()), latestRead(pages) + 1);
}

export function markPagesChanged(qc: QueryClient, messageIds: readonly string[]): void {
  if (messageIds.length === 0) return;
  const changed = new Set(messageIds);
  for (const query of qc.getQueryCache().findAll({ queryKey: ["mailbox"] })) {
    const data = query.state.data as InfiniteData<MailboxPage> | undefined;
    if (!data) continue;
    const holds = (page: MailboxPage) =>
      page.mailbox.groups.some((group) =>
        group.rows.some((row) => (row.message_ids ?? [row.id]).some((id) => changed.has(id))),
      );
    if (!data.pages.some(holds)) continue;
    qc.setQueryData<InfiniteData<MailboxPage>>(
      query.queryKey,
      {
        ...data,
        pages: data.pages.map((page) =>
          holds(page) ? Object.assign({}, page, { read: MUST_READ }) : page,
        ),
      },
      { updatedAt: query.state.dataUpdatedAt },
    );
  }
}
