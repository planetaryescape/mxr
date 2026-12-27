import { parseCalendarDate } from "@/lib/format";
import type { CalendarPartstatView } from "@/features/mailbox/types";
import type { CalDavEventData, CalendarEventData, CalendarInviteData } from "./api";

export type CalendarSource = "caldav" | "invite" | "detected";

export interface CalendarItem {
  id: string;
  source: CalendarSource;
  uid: string | null;
  recurrenceId: string | null;
  title: string;
  allDay: boolean;
  startDayKey: string | null;
  endDayKey: string | null;
  startMs: number | null;
  endMs: number | null;
  timeLabel: string;
  location: string | null;
  organizer: string | null;
  description: string | null;
  statusLabel: string | null;
  cancelled: boolean;
  syncedToCalDav: boolean;
  hasCalDavWritebackLink: boolean;
  caldavHost: string | null;
  caldavHref: string | null;
  messageId: string | null;
  threadId: string | null;
  viewerPartstat: CalendarPartstatView | null;
  invite: CalendarInviteData | null;
  detectedEvent: CalendarEventData | null;
  caldavEvent: CalDavEventData | null;
}

export interface DayCell {
  dayKey: string;
  year: number;
  month: number;
  day: number;
  inCurrentMonth: boolean;
  isToday: boolean;
}

export interface AgendaGroup {
  dayKey: string | null;
  label: string;
  isToday: boolean;
  items: CalendarItem[];
}

const TIME_FORMAT = new Intl.DateTimeFormat(undefined, {
  hour: "numeric",
  minute: "2-digit",
});

const DAY_HEADING_FORMAT = new Intl.DateTimeFormat(undefined, {
  weekday: "short",
  day: "numeric",
  month: "short",
});

const DAY_HEADING_YEAR_FORMAT = new Intl.DateTimeFormat(undefined, {
  weekday: "short",
  day: "numeric",
  month: "short",
  year: "numeric",
});

const MONTH_HEADING_FORMAT = new Intl.DateTimeFormat(undefined, {
  month: "long",
  year: "numeric",
});

function pad2(n: number): string {
  return String(n).padStart(2, "0");
}

export function makeDayKey(year: number, month: number, day: number): string {
  return `${year}-${pad2(month)}-${pad2(day)}`;
}

export function parseDayKey(dayKey: string): { year: number; month: number; day: number } | null {
  const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(dayKey);
  if (!m) return null;
  return { year: Number(m[1]), month: Number(m[2]), day: Number(m[3]) };
}

export function localDayKey(date: Date): string {
  return makeDayKey(date.getFullYear(), date.getMonth() + 1, date.getDate());
}

export function utcDayKey(date: Date): string {
  return makeDayKey(date.getUTCFullYear(), date.getUTCMonth() + 1, date.getUTCDate());
}

export function shiftDayKey(dayKey: string, deltaDays: number): string {
  const parts = parseDayKey(dayKey);
  if (!parts) return dayKey;
  const d = new Date(Date.UTC(parts.year, parts.month - 1, parts.day + deltaDays));
  return utcDayKey(d);
}

export function shiftMonth(
  year: number,
  month: number,
  deltaMonths: number,
): { year: number; month: number } {
  const d = new Date(Date.UTC(year, month - 1 + deltaMonths, 1));
  return { year: d.getUTCFullYear(), month: d.getUTCMonth() + 1 };
}

export function formatMonthHeading(year: number, month: number): string {
  return MONTH_HEADING_FORMAT.format(new Date(year, month - 1, 1));
}

export function formatDayHeading(dayKey: string, todayKey: string): string {
  if (dayKey === todayKey) return "Today";
  if (dayKey === shiftDayKey(todayKey, 1)) return "Tomorrow";
  if (dayKey === shiftDayKey(todayKey, -1)) return "Yesterday";
  const parts = parseDayKey(dayKey);
  const todayParts = parseDayKey(todayKey);
  if (!parts) return dayKey;
  const date = new Date(parts.year, parts.month - 1, parts.day);
  if (todayParts && parts.year === todayParts.year) {
    return DAY_HEADING_FORMAT.format(date);
  }
  return DAY_HEADING_YEAR_FORMAT.format(date);
}

function extractPlainDateKey(raw: string | null | undefined): string | null {
  if (!raw) return null;
  const trimmed = raw.trim();
  const compact = /^(\d{4})(\d{2})(\d{2})$/.exec(trimmed);
  if (compact) return `${compact[1]}-${compact[2]}-${compact[3]}`;
  const dashed = /^(\d{4})-(\d{2})-(\d{2})/.exec(trimmed);
  if (dashed) return `${dashed[1]}-${dashed[2]}-${dashed[3]}`;
  return null;
}

function resolveEventSpan(params: {
  allDay: boolean;
  startUtcSeconds?: number | null;
  endUtcSeconds?: number | null;
  startRaw?: string | null;
  endRaw?: string | null;
}): {
  startDayKey: string | null;
  endDayKey: string | null;
  startMs: number | null;
  endMs: number | null;
  timeLabel: string;
} {
  const { allDay, startUtcSeconds, endUtcSeconds, startRaw, endRaw } = params;

  if (allDay) {
    const startFromText = extractPlainDateKey(startRaw);
    const startDate =
      typeof startUtcSeconds === "number"
        ? new Date(startUtcSeconds * 1000)
        : parseCalendarDate(startRaw);
    const startDayKey = startFromText ?? (startDate ? utcDayKey(startDate) : null);

    let endDayKey = startDayKey;
    const endFromText = extractPlainDateKey(endRaw);
    if (endFromText && startDayKey) {
      endDayKey = endFromText > startDayKey ? shiftDayKey(endFromText, -1) : startDayKey;
    } else if (typeof endUtcSeconds === "number" && startDayKey) {
      const endKey = utcDayKey(new Date(endUtcSeconds * 1000));
      endDayKey = endKey > startDayKey ? shiftDayKey(endKey, -1) : startDayKey;
    } else if (endRaw && startDayKey) {
      const endDate = parseCalendarDate(endRaw);
      if (endDate) {
        const endKey = utcDayKey(endDate);
        endDayKey = endKey > startDayKey ? shiftDayKey(endKey, -1) : startDayKey;
      }
    }

    const startMs =
      startDayKey && parseDayKey(startDayKey)
        ? (() => {
            const p = parseDayKey(startDayKey)!;
            return new Date(p.year, p.month - 1, p.day).getTime();
          })()
        : null;
    return {
      startDayKey,
      endDayKey,
      startMs,
      endMs: null,
      timeLabel: "All day",
    };
  }

  const startDate =
    typeof startUtcSeconds === "number"
      ? new Date(startUtcSeconds * 1000)
      : parseCalendarDate(startRaw);
  const endDate =
    typeof endUtcSeconds === "number" ? new Date(endUtcSeconds * 1000) : parseCalendarDate(endRaw);

  if (!startDate) {
    const fallbackDay = extractPlainDateKey(startRaw);
    return {
      startDayKey: fallbackDay,
      endDayKey: fallbackDay,
      startMs: null,
      endMs: null,
      timeLabel: startRaw?.trim() || "Undated",
    };
  }

  const startDayKey = localDayKey(startDate);
  let endDayKey = startDayKey;
  if (endDate && endDate.getTime() > startDate.getTime()) {
    const adjustedEnd = new Date(endDate.getTime() - 1);
    const candidate = localDayKey(adjustedEnd);
    if (candidate >= startDayKey) {
      endDayKey = candidate;
    }
  }

  const startText = TIME_FORMAT.format(startDate);
  const timeLabel =
    endDate && endDate.getTime() > startDate.getTime()
      ? `${startText} to ${TIME_FORMAT.format(endDate)}`
      : startText;

  return {
    startDayKey,
    endDayKey,
    startMs: startDate.getTime(),
    endMs: endDate ? endDate.getTime() : null,
    timeLabel,
  };
}

function normalizeUid(uid: string | null | undefined): string | null {
  const trimmed = uid?.trim();
  return trimmed ? trimmed.toLowerCase() : null;
}

function inviteStatusLabel(
  partstat: CalendarPartstatView | null,
  cancelled: boolean,
): string | null {
  if (cancelled) return "Cancelled";
  switch (partstat) {
    case "accepted":
      return "Accepted";
    case "tentative":
      return "Tentative";
    case "declined":
      return "Declined";
    case "needs_action":
      return "Needs reply";
    case "delegated":
      return "Delegated";
    default:
      return null;
  }
}

function recurrenceKey(recId: string | null | undefined): string {
  return (recId ?? "").trim().toLowerCase();
}

export function buildCalendarItems(params: {
  invites: CalendarInviteData[];
  detectedEvents: CalendarEventData[];
  caldavEvents: CalDavEventData[];
  caldavHost: string | null;
}): CalendarItem[] {
  const { invites, detectedEvents, caldavEvents, caldavHost } = params;
  const detectedByMessage = new Map(detectedEvents.map((ev) => [ev.message_id, ev]));
  const items: CalendarItem[] = [];
  const usedMessageIds = new Set<string>();
  const byHref = new Map<string, CalendarItem>();
  const byUid = new Map<string, CalendarItem>();

  const indexItem = (item: CalendarItem) => {
    const rec = recurrenceKey(item.recurrenceId);
    if (item.caldavHref) {
      byHref.set(`${item.caldavHref}\u0000${rec}`, item);
    }
    const normUid = normalizeUid(item.uid);
    if (normUid) {
      byUid.set(`${normUid}\u0000${rec}`, item);
    }
  };

  for (const invite of invites) {
    usedMessageIds.add(invite.message_id);
    const meta = invite.metadata;
    const linked = detectedByMessage.get(invite.message_id) ?? null;
    const cancelled =
      (meta.method ?? "").toUpperCase() === "CANCEL" ||
      (meta.status ?? "").toUpperCase() === "CANCELLED";
    const span = resolveEventSpan({
      allDay: Boolean(meta.all_day),
      startRaw: meta.starts_at_utc || meta.starts_at,
      endRaw: meta.ends_at_utc || meta.ends_at,
    });
    const organizer = meta.organizer
      ? meta.organizer.name
        ? `${meta.organizer.name} (${meta.organizer.email})`
        : meta.organizer.email
      : null;
    const item: CalendarItem = {
      id: `invite:${invite.id}`,
      source: "invite",
      uid: meta.uid ?? linked?.uid ?? null,
      recurrenceId: meta.recurrence_id ?? null,
      title: meta.summary?.trim() || "(Untitled invite)",
      allDay: Boolean(meta.all_day),
      startDayKey: span.startDayKey,
      endDayKey: span.endDayKey,
      startMs: span.startMs,
      endMs: span.endMs,
      timeLabel: span.timeLabel,
      location: meta.location?.trim() || linked?.location_or_url || null,
      organizer,
      description: meta.description?.trim() || null,
      statusLabel: inviteStatusLabel(meta.viewer_partstat ?? null, cancelled),
      cancelled,
      syncedToCalDav: Boolean(linked?.caldav_href),
      hasCalDavWritebackLink: Boolean(linked?.caldav_href),
      caldavHost: linked?.caldav_href ? caldavHost : null,
      caldavHref: linked?.caldav_href ?? null,
      messageId: invite.message_id,
      threadId: invite.thread_id ?? linked?.thread_id ?? null,
      viewerPartstat: meta.viewer_partstat ?? null,
      invite,
      detectedEvent: linked,
      caldavEvent: null,
    };
    items.push(item);
    indexItem(item);
  }

  for (const ev of detectedEvents) {
    if (usedMessageIds.has(ev.message_id)) continue;
    const cancelled = ev.stage === "cancelled";
    const span = resolveEventSpan({
      allDay: Boolean(ev.all_day),
      startUtcSeconds: ev.starts_at_utc,
      endUtcSeconds: ev.ends_at_utc,
      startRaw: ev.starts_at_text,
      endRaw: ev.ends_at_text,
    });
    const item: CalendarItem = {
      id: `detected:${ev.id}`,
      source: "detected",
      uid: ev.uid || null,
      recurrenceId: null,
      title: ev.title.trim() || "(Untitled event)",
      allDay: Boolean(ev.all_day),
      startDayKey: span.startDayKey,
      endDayKey: span.endDayKey,
      startMs: span.startMs,
      endMs: span.endMs,
      timeLabel: span.timeLabel,
      location: ev.location_or_url ?? null,
      organizer: ev.organizer ?? null,
      description: ev.confirmation_ref ? `Ref ${ev.confirmation_ref}` : null,
      statusLabel: ev.stage ? ev.stage.charAt(0).toUpperCase() + ev.stage.slice(1) : null,
      cancelled,
      syncedToCalDav: Boolean(ev.caldav_href),
      hasCalDavWritebackLink: Boolean(ev.caldav_href),
      caldavHost: ev.caldav_href ? caldavHost : null,
      caldavHref: ev.caldav_href ?? null,
      messageId: ev.message_id,
      threadId: ev.thread_id,
      viewerPartstat: null,
      invite: null,
      detectedEvent: ev,
      caldavEvent: null,
    };
    items.push(item);
    indexItem(item);
  }

  for (const cev of caldavEvents) {
    const rec = recurrenceKey(cev.recurrence_id);
    const normUid = normalizeUid(cev.uid) ?? "";
    const matched =
      byHref.get(`${cev.href}\u0000${rec}`) ??
      (normUid ? byUid.get(`${normUid}\u0000${rec}`) : undefined);
    const cancelled = (cev.status ?? "").toUpperCase() === "CANCELLED";
    const span = resolveEventSpan({
      allDay: Boolean(cev.all_day),
      startUtcSeconds: cev.starts_at_utc,
      endUtcSeconds: cev.ends_at_utc,
      startRaw: cev.starts_at_text,
      endRaw: cev.ends_at_text,
    });
    if (matched) {
      matched.syncedToCalDav = true;
      matched.caldavHost = caldavHost;
      matched.caldavHref = cev.href;
      matched.caldavEvent = cev;
      if (cev.title.trim()) {
        matched.title = cev.title.trim();
      }
      if (span.startDayKey) {
        matched.allDay = Boolean(cev.all_day);
        matched.startDayKey = span.startDayKey;
        matched.endDayKey = span.endDayKey;
        matched.startMs = span.startMs;
        matched.endMs = span.endMs;
        matched.timeLabel = span.timeLabel;
      }
      if (cev.location) {
        matched.location = cev.location;
      }
      if (cancelled) {
        matched.cancelled = true;
        matched.statusLabel = "Cancelled";
      }
      continue;
    }

    items.push({
      id: `caldav:${cev.uid}:${cev.recurrence_id ?? cev.href}`,
      source: "caldav",
      uid: cev.uid,
      recurrenceId: cev.recurrence_id ?? null,
      title: cev.title.trim() || "(Untitled event)",
      allDay: Boolean(cev.all_day),
      startDayKey: span.startDayKey,
      endDayKey: span.endDayKey,
      startMs: span.startMs,
      endMs: span.endMs,
      timeLabel: span.timeLabel,
      location: cev.location ?? null,
      organizer: cev.organizer ?? null,
      description: cev.description ?? null,
      statusLabel: cancelled ? "Cancelled" : caldavHost || "CalDAV",
      cancelled,
      syncedToCalDav: true,
      hasCalDavWritebackLink: false,
      caldavHost,
      caldavHref: cev.href,
      messageId: null,
      threadId: null,
      viewerPartstat: null,
      invite: null,
      detectedEvent: null,
      caldavEvent: cev,
    });
  }

  return sortCalendarItems(items);
}

export function sortCalendarItems(items: CalendarItem[]): CalendarItem[] {
  return items.toSorted((a, b) => {
    if (a.startDayKey && !b.startDayKey) return -1;
    if (!a.startDayKey && b.startDayKey) return 1;
    if (a.startDayKey && b.startDayKey && a.startDayKey !== b.startDayKey) {
      return a.startDayKey.localeCompare(b.startDayKey);
    }
    if (a.allDay !== b.allDay) return a.allDay ? -1 : 1;
    if (a.startMs !== null && b.startMs !== null && a.startMs !== b.startMs) {
      return a.startMs - b.startMs;
    }
    return a.title.localeCompare(b.title);
  });
}

export function buildMonthGrid(year: number, month: number, todayKey: string): DayCell[] {
  const firstOfMonth = new Date(Date.UTC(year, month - 1, 1));
  const jsWeekday = firstOfMonth.getUTCDay();
  const mondayOffset = (jsWeekday + 6) % 7;
  const daysInMonth = new Date(Date.UTC(year, month, 0)).getUTCDate();
  const totalCells = mondayOffset + daysInMonth > 35 ? 42 : 35;

  const cells: DayCell[] = [];
  for (let i = 0; i < totalCells; i += 1) {
    const d = new Date(Date.UTC(year, month - 1, 1 - mondayOffset + i));
    const cellYear = d.getUTCFullYear();
    const cellMonth = d.getUTCMonth() + 1;
    const cellDay = d.getUTCDate();
    const dayKey = makeDayKey(cellYear, cellMonth, cellDay);
    cells.push({
      dayKey,
      year: cellYear,
      month: cellMonth,
      day: cellDay,
      inCurrentMonth: cellYear === year && cellMonth === month,
      isToday: dayKey === todayKey,
    });
  }
  return cells;
}

export function buildWeekDays(anchorDayKey: string, todayKey: string): DayCell[] {
  const parts = parseDayKey(anchorDayKey);
  if (!parts) return [];
  const anchor = new Date(Date.UTC(parts.year, parts.month - 1, parts.day));
  const mondayOffset = (anchor.getUTCDay() + 6) % 7;
  const cells: DayCell[] = [];
  for (let i = 0; i < 7; i += 1) {
    const d = new Date(Date.UTC(parts.year, parts.month - 1, parts.day - mondayOffset + i));
    const year = d.getUTCFullYear();
    const month = d.getUTCMonth() + 1;
    const day = d.getUTCDate();
    const dayKey = makeDayKey(year, month, day);
    cells.push({
      dayKey,
      year,
      month,
      day,
      inCurrentMonth: true,
      isToday: dayKey === todayKey,
    });
  }
  return cells;
}

export function itemsForDay(items: CalendarItem[], dayKey: string): CalendarItem[] {
  const matching = items.filter((item) => {
    if (!item.startDayKey) return false;
    const endKey = item.endDayKey ?? item.startDayKey;
    return dayKey >= item.startDayKey && dayKey <= endKey;
  });
  return sortCalendarItems(matching);
}

export function groupAgendaItems(
  items: CalendarItem[],
  todayKey: string,
  includePast: boolean,
): AgendaGroup[] {
  const byDay = new Map<string, CalendarItem[]>();
  const undated: CalendarItem[] = [];

  for (const item of items) {
    if (!item.startDayKey) {
      undated.push(item);
      continue;
    }
    const endKey = item.endDayKey ?? item.startDayKey;
    if (!includePast && endKey < todayKey) continue;
    const bucketKey =
      item.startDayKey < todayKey && endKey >= todayKey ? todayKey : item.startDayKey;
    const list = byDay.get(bucketKey) ?? [];
    list.push(item);
    byDay.set(bucketKey, list);
  }

  const groups: AgendaGroup[] = [...byDay.entries()]
    .toSorted(([a], [b]) => a.localeCompare(b))
    .map(([dayKey, list]) => ({
      dayKey,
      label: formatDayHeading(dayKey, todayKey),
      isToday: dayKey === todayKey,
      items: sortCalendarItems(list),
    }));

  if (undated.length > 0) {
    groups.push({
      dayKey: null,
      label: "Undated",
      isToday: false,
      items: sortCalendarItems(undated),
    });
  }
  return groups;
}

export function caldavWindowForAnchor(
  year: number,
  month: number,
): {
  startUtc: number;
  endUtc: number;
} {
  const start = new Date(Date.UTC(year, month - 2, 1, 0, 0, 0));
  const end = new Date(Date.UTC(year, month + 2, 1, 0, 0, 0));
  return {
    startUtc: Math.floor(start.getTime() / 1000),
    endUtc: Math.floor(end.getTime() / 1000),
  };
}

export function caldavWindowForWeek(anchorDayKey: string): {
  startUtc: number;
  endUtc: number;
} {
  const startKey = shiftDayKey(anchorDayKey, -21);
  const endKey = shiftDayKey(anchorDayKey, 28);
  const startParts = parseDayKey(startKey);
  const endParts = parseDayKey(endKey);
  const start = startParts
    ? new Date(Date.UTC(startParts.year, startParts.month - 1, startParts.day, 0, 0, 0))
    : new Date(Date.now() - 21 * 86_400_000);
  const end = endParts
    ? new Date(Date.UTC(endParts.year, endParts.month - 1, endParts.day, 23, 59, 59))
    : new Date(Date.now() + 28 * 86_400_000);
  return {
    startUtc: Math.floor(start.getTime() / 1000),
    endUtc: Math.floor(end.getTime() / 1000),
  };
}

export function caldavWindowForAgenda(
  todayKey: string,
  includePast: boolean,
  monthsAhead: number,
  monthsBack: number,
): {
  startUtc: number;
  endUtc: number;
  rangeLabel: string;
} {
  const parts = parseDayKey(todayKey);
  const year = parts?.year ?? new Date().getUTCFullYear();
  const month = parts?.month ?? new Date().getUTCMonth() + 1;
  const day = parts?.day ?? new Date().getUTCDate();
  const start = includePast
    ? new Date(Date.UTC(year, month - 1 - monthsBack, 1, 0, 0, 0))
    : new Date(Date.UTC(year, month - 1, day - 1, 0, 0, 0));
  const end = new Date(Date.UTC(year, month - 1 + monthsAhead, day, 23, 59, 59));
  const fmt = new Intl.DateTimeFormat(undefined, {
    month: "short",
    day: "numeric",
    year: "numeric",
    timeZone: "UTC",
  });
  return {
    startUtc: Math.floor(start.getTime() / 1000),
    endUtc: Math.floor(end.getTime() / 1000),
    rangeLabel: `${fmt.format(start)} to ${fmt.format(end)}`,
  };
}
