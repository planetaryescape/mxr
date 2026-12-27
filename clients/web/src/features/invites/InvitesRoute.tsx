import { useEffect, useMemo, useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import {
  AlertCircle,
  Calendar,
  CalendarPlus,
  Check,
  Download,
  HelpCircle,
  MoreHorizontal,
  Trash2,
  X,
} from "lucide-react";
import { toast } from "sonner";

import {
  deleteCalendarEventCalDav,
  downloadCalendarIcs,
  fetchCalDavEvents,
  fetchCalDavStatus,
  fetchCalendarEvents,
  fetchInvites,
  pushCalendarEventCalDav,
  type CalendarEventData,
  type CalendarInviteData,
} from "./api";
import {
  AgendaCalendarView,
  MonthCalendarView,
  WeekCalendarView,
  type CalendarEventActions,
} from "./CalendarViews";
import {
  buildCalendarItems,
  caldavWindowForAgenda,
  caldavWindowForAnchor,
  caldavWindowForWeek,
  localDayKey,
  parseDayKey,
  shiftDayKey,
  shiftMonth,
  type CalendarItem,
  type CalendarSource,
} from "./calendarModel";
import { Page } from "@/components/Page";
import { PageEmpty, PageError, PageSkeleton } from "@/components/PageParts";
import { Row, RowVerb } from "@/components/Row";
import { Segmented } from "@/components/Segmented";
import { useLitRow, type LitRowProps } from "@/components/useLitRow";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { formatLongDate, parseCalendarDate } from "@/lib/format";
import { cn } from "@/lib/utils";
import type { CalendarMetadataView, CalendarPartstatView } from "@/features/mailbox/types";
import {
  openInviteComment,
  useInviteResponse,
  type InviteAction,
} from "@/features/invites/useInviteResponse";
import { respondToInvite, useInviteRsvp } from "@/features/invites/inviteResponse";
import { useUiPrefs } from "@/state/uiPrefsStore";
import { useHeldPending } from "@/hooks/useDelayedPending";

const PARTSTAT_LABELS: Record<CalendarPartstatView, string> = {
  accepted: "Accepted",
  tentative: "Tentative",
  declined: "Declined",
  needs_action: "Needs action",
  delegated: "Delegated",
};

const PARTSTAT_TONE: Record<CalendarPartstatView, string> = {
  accepted: "text-success",
  tentative: "text-warning",
  declined: "text-destructive",
  needs_action: "text-muted-foreground",
  delegated: "text-muted-foreground",
};

function isCancelled(metadata: CalendarMetadataView): boolean {
  return (
    (metadata.method ?? "").toUpperCase() === "CANCEL" ||
    (metadata.status ?? "").toUpperCase() === "CANCELLED"
  );
}

function isRequest(metadata: CalendarMetadataView): boolean {
  const method = (metadata.method ?? "").toUpperCase();
  return method === "" || method === "REQUEST";
}

const ALL_DAY_DATE_FORMAT = new Intl.DateTimeFormat(undefined, {
  dateStyle: "medium",
  timeZone: "UTC",
});

function formatAllDayRange(startDate: Date, endDate: Date | null): string {
  const startLabel = ALL_DAY_DATE_FORMAT.format(startDate);
  if (!endDate) return startLabel;
  const inclusiveEndMs =
    endDate.getTime() > startDate.getTime()
      ? endDate.getTime() - 86_400_000
      : endDate.getTime();
  const inclusiveEnd = new Date(inclusiveEndMs);
  const endLabel = ALL_DAY_DATE_FORMAT.format(inclusiveEnd);
  return endLabel === startLabel ? startLabel : `${startLabel} to ${endLabel}`;
}

function handleDownloadIcs(messageId: string): void {
  void downloadCalendarIcs(messageId).catch((error: unknown) => {
    const description = error instanceof Error ? error.message : String(error);
    toast.error("Could not download .ics", { description });
  });
}

async function runCalDavPush(
  messageId: string,
  invalidate: () => Promise<void>,
): Promise<void> {
  try {
    const preview = await pushCalendarEventCalDav(messageId, { dryRun: true });
    const lines = [
      `${preview.action === "update" ? "Update" : "Push"} "${preview.title}" on CalDAV?`,
      `Target: ${preview.target_url}`,
    ];
    const warnings = preview.warnings ?? [];
    if (warnings.length > 0) {
      lines.push("", "Warnings:", ...warnings.map((w) => `- ${w}`));
    }
    if (!window.confirm(lines.join("\n"))) return;
    const result = await pushCalendarEventCalDav(messageId, { dryRun: false });
    await invalidate();
    toast.success(result.created ? "Pushed event to CalDAV" : "Updated event in CalDAV", {
      description: result.title,
    });
  } catch (error: unknown) {
    const description = error instanceof Error ? error.message : String(error);
    toast.error("CalDAV push failed", { description });
  }
}

async function runCalDavDelete(
  messageId: string,
  invalidate: () => Promise<void>,
): Promise<void> {
  try {
    const preview = await deleteCalendarEventCalDav(messageId, { dryRun: true });
    const message = `Remove "${preview.title}" from CalDAV?\nTarget: ${preview.target_url}`;
    if (!window.confirm(message)) return;
    const result = await deleteCalendarEventCalDav(messageId, { dryRun: false });
    await invalidate();
    toast.success("Removed event from CalDAV", { description: result.title });
  } catch (error: unknown) {
    const description = error instanceof Error ? error.message : String(error);
    toast.error("CalDAV remove failed", { description });
  }
}

function whenText(metadata: CalendarMetadataView): string {
  const startRaw = metadata.starts_at_utc || metadata.starts_at;
  if (!startRaw) return "";
  const endRaw = metadata.ends_at_utc || metadata.ends_at;
  const startDate = parseCalendarDate(startRaw);
  const endDate = endRaw ? parseCalendarDate(endRaw) : null;
  if (metadata.all_day && startDate) {
    return formatAllDayRange(startDate, endDate);
  }
  const start = formatLongDate(startRaw) || startRaw;
  if (!endRaw) return start;
  if (!startDate || !endDate) {
    return `${start} to ${endRaw}`;
  }
  const sameDay = startDate.toDateString() === endDate.toDateString();
  const endText = sameDay
    ? endDate.toLocaleTimeString(undefined, { hour: "numeric", minute: "2-digit" })
    : formatLongDate(endRaw) || endRaw;
  return `${start} to ${endText}`;
}

function organizerText(metadata: CalendarMetadataView): string {
  const org = metadata.organizer;
  if (!org) return "";
  return org.name ? `${org.name} <${org.email}>` : org.email;
}

function InviteRow({
  invite,
  rowProps,
  caldavConnected,
  syncedToCalDav,
  onCalDavChanged,
}: {
  invite: CalendarInviteData;
  rowProps: LitRowProps;
  caldavConnected: boolean;
  syncedToCalDav: boolean;
  onCalDavChanged: () => Promise<void>;
}) {
  const { metadata, message_id } = invite;
  const { begin, pendingAction } = useInviteResponse({ messageId: message_id });

  const cancelled = isCancelled(metadata);
  const viewerPartstat: CalendarPartstatView | null = metadata.viewer_partstat ?? null;
  const showActions =
    isRequest(metadata) &&
    !cancelled &&
    (viewerPartstat === null ||
      viewerPartstat === "needs_action" ||
      viewerPartstat === "delegated");

  const handleComment = (action: InviteAction) => openInviteComment(message_id, action);
  const secondary = [whenText(metadata), metadata.location, organizerText(metadata)]
    .filter(Boolean)
    .join(" · ");
  return (
    <Row
      accountId={invite.account_id}
      {...rowProps}
      lead={<Calendar aria-hidden className="size-4 text-text-3" />}
      primary={
        <span className={cancelled ? "line-through text-text-3" : undefined}>
          {metadata.summary || "(no title)"}
        </span>
      }
      secondary={secondary || undefined}
      trail={
        <span className="flex items-center gap-2">
          {syncedToCalDav ? <span className="text-success">CalDAV</span> : null}
          {cancelled ? (
            <span className="text-danger">Cancelled</span>
          ) : metadata.is_update ? (
            <span className="text-cue">Updated</span>
          ) : viewerPartstat && !showActions ? (
            <span className={PARTSTAT_TONE[viewerPartstat]}>
              {PARTSTAT_LABELS[viewerPartstat]}
            </span>
          ) : null}
        </span>
      }
      verbs={
        showActions ? (
          <div role="group" aria-label="Invite response" className="flex items-center gap-1">
            <RowVerb
              label="Accept"
              Icon={Check}
              className={cn(pendingAction === "accept" && "text-text-1")}
              onClick={() => pendingAction === null && begin("accept")}
            />
            <RowVerb
              label="Tentative"
              Icon={HelpCircle}
              className={cn(pendingAction === "tentative" && "text-text-1")}
              onClick={() => pendingAction === null && begin("tentative")}
            />
            <RowVerb
              label="Decline"
              Icon={X}
              className={cn(pendingAction === "decline" && "text-text-1")}
              onClick={() => pendingAction === null && begin("decline")}
            />
            <DropdownMenu>
              <DropdownMenuTrigger asChild>
                <Button
                  variant="ghost"
                  size="icon-sm"
                  aria-label="More invite actions"
                  className="text-text-2"
                >
                  <MoreHorizontal className="size-3.5" />
                </Button>
              </DropdownMenuTrigger>
              <DropdownMenuContent align="end">
                <DropdownMenuItem onSelect={() => handleComment("accept")}>
                  Accept with comment
                </DropdownMenuItem>
                <DropdownMenuItem onSelect={() => handleComment("tentative")}>
                  Maybe with comment
                </DropdownMenuItem>
                <DropdownMenuItem onSelect={() => handleComment("decline")}>
                  Decline with comment
                </DropdownMenuItem>
                <DropdownMenuItem onSelect={() => handleDownloadIcs(message_id)}>
                  Download .ics
                </DropdownMenuItem>
                {caldavConnected ? (
                  <DropdownMenuItem
                    onSelect={() => void runCalDavPush(message_id, onCalDavChanged)}
                  >
                    {syncedToCalDav ? "Update in CalDAV" : "Push to CalDAV"}
                  </DropdownMenuItem>
                ) : null}
                {caldavConnected && syncedToCalDav ? (
                  <DropdownMenuItem
                    onSelect={() => void runCalDavDelete(message_id, onCalDavChanged)}
                  >
                    Remove from CalDAV
                  </DropdownMenuItem>
                ) : null}
              </DropdownMenuContent>
            </DropdownMenu>
          </div>
        ) : (
          <div className="flex items-center gap-1">
            {caldavConnected ? (
              <RowVerb
                label={syncedToCalDav ? "Update in CalDAV" : "Push to CalDAV"}
                Icon={CalendarPlus}
                onClick={() => void runCalDavPush(message_id, onCalDavChanged)}
              />
            ) : null}
            {caldavConnected && syncedToCalDav ? (
              <RowVerb
                label="Remove from CalDAV"
                Icon={Trash2}
                onClick={() => void runCalDavDelete(message_id, onCalDavChanged)}
              />
            ) : null}
            <RowVerb
              label="Download .ics"
              Icon={Download}
              onClick={() => handleDownloadIcs(message_id)}
            />
          </div>
        )
      }
    />
  );
}

const EVENT_KIND_LABELS: Record<string, string> = {
  meeting: "Meeting",
  appointment: "Appointment",
  reservation: "Reservation",
  ticket_or_social: "Event",
};

const EVENT_STAGE_LABELS: Record<string, string> = {
  proposed: "Proposed",
  invited: "Invited",
  confirmed: "Confirmed",
  updated: "Updated",
  cancelled: "Cancelled",
  reminder: "Reminder",
  rsvp_reply: "RSVP reply",
};

function eventWhenText(event: CalendarEventData): string {
  if (typeof event.starts_at_utc === "number") {
    const startDate = new Date(event.starts_at_utc * 1000);
    const endDate =
      typeof event.ends_at_utc === "number" ? new Date(event.ends_at_utc * 1000) : null;
    if (event.all_day) {
      return formatAllDayRange(startDate, endDate);
    }
    const startIso = startDate.toISOString();
    const start = formatLongDate(startIso) || event.starts_at_text || "";
    if (endDate) {
      const endIso = endDate.toISOString();
      const sameDay = startDate.toDateString() === endDate.toDateString();
      const endText = sameDay
        ? endDate.toLocaleTimeString(undefined, { hour: "numeric", minute: "2-digit" })
        : formatLongDate(endIso) || event.ends_at_text || "";
      if (endText) return `${start} to ${endText}`;
    }
    return start;
  }
  if (event.starts_at_text && event.ends_at_text) {
    return `${event.starts_at_text} to ${event.ends_at_text}`;
  }
  return event.starts_at_text || "";
}

function EventRow({
  event,
  rowProps,
  caldavConnected,
  onCalDavChanged,
}: {
  event: CalendarEventData;
  rowProps: LitRowProps;
  caldavConnected: boolean;
  onCalDavChanged: () => Promise<void>;
}) {
  const cancelled = event.stage === "cancelled";
  const kindLabel = EVENT_KIND_LABELS[event.event_kind] ?? event.event_kind;
  const stageLabel = EVENT_STAGE_LABELS[event.stage] ?? event.stage;
  const syncedToCalDav = Boolean(event.caldav_href);
  const canExport = typeof event.starts_at_utc === "number";
  const secondary = [
    kindLabel,
    eventWhenText(event),
    event.location_or_url,
    event.organizer,
    event.confirmation_ref ? `Ref ${event.confirmation_ref}` : null,
  ]
    .filter(Boolean)
    .join(" · ");

  return (
    <Row
      accountId={event.account_id}
      {...rowProps}
      lead={<Calendar aria-hidden className="size-4 text-text-3" />}
      primary={
        <span className={cancelled ? "line-through text-text-3" : undefined}>
          {event.title || "(no title)"}
        </span>
      }
      secondary={secondary || undefined}
      trail={
        <span className="flex items-center gap-2">
          {syncedToCalDav ? <span className="text-success">CalDAV</span> : null}
          <span
            className={
              cancelled
                ? "text-danger"
                : event.stage === "updated"
                  ? "text-cue"
                  : "text-muted-foreground"
            }
          >
            {stageLabel}
          </span>
        </span>
      }
      verbs={
        canExport || syncedToCalDav ? (
          <div className="flex items-center gap-1">
            {caldavConnected && canExport ? (
              <RowVerb
                label={syncedToCalDav ? "Update in CalDAV" : "Push to CalDAV"}
                Icon={CalendarPlus}
                onClick={() => void runCalDavPush(event.message_id, onCalDavChanged)}
              />
            ) : null}
            {caldavConnected && syncedToCalDav ? (
              <RowVerb
                label="Remove from CalDAV"
                Icon={Trash2}
                onClick={() => void runCalDavDelete(event.message_id, onCalDavChanged)}
              />
            ) : null}
            {canExport ? (
              <RowVerb
                label="Download .ics"
                Icon={Download}
                onClick={() => handleDownloadIcs(event.message_id)}
              />
            ) : null}
          </div>
        ) : undefined
      }
    />
  );
}

type CalendarMode = "month" | "week" | "agenda" | "invites";
type SourceFilter = "all" | CalendarSource;

const VIEW_OPTIONS: readonly (readonly [CalendarMode, string])[] = [
  ["month", "Month"],
  ["week", "Week"],
  ["agenda", "Agenda"],
  ["invites", "Invites"],
];

const SOURCE_OPTIONS: readonly (readonly [SourceFilter, string])[] = [
  ["all", "All"],
  ["caldav", "CalDAV"],
  ["invite", "Invites"],
  ["detected", "From mail"],
];

export function InvitesRoute() {
  const queryClient = useQueryClient();
  const account = useUiPrefs((s) => s.accountScope) ?? undefined;
  const [todayKey, setTodayKey] = useState(() => localDayKey(new Date()));
  const todayParts = useMemo(
    () =>
      parseDayKey(todayKey) ?? {
        year: new Date().getFullYear(),
        month: new Date().getMonth() + 1,
        day: new Date().getDate(),
      },
    [todayKey],
  );

  useEffect(() => {
    const syncToday = () => {
      const next = localDayKey(new Date());
      setTodayKey((prev) => (prev === next ? prev : next));
    };
    const now = new Date();
    const nextMidnight = new Date(
      now.getFullYear(),
      now.getMonth(),
      now.getDate() + 1,
      0,
      0,
      1,
    );
    const delayMs = Math.max(1000, nextMidnight.getTime() - now.getTime());
    const timer = window.setTimeout(syncToday, delayMs);
    const onVisibility = () => {
      if (document.visibilityState === "visible") syncToday();
    };
    window.addEventListener("focus", syncToday);
    document.addEventListener("visibilitychange", onVisibility);
    return () => {
      window.clearTimeout(timer);
      window.removeEventListener("focus", syncToday);
      document.removeEventListener("visibilitychange", onVisibility);
    };
  }, [todayKey]);

  const [mode, setMode] = useState<CalendarMode>("month");
  const [sourceFilter, setSourceFilter] = useState<SourceFilter>("all");
  const [viewYear, setViewYear] = useState(todayParts.year);
  const [viewMonth, setViewMonth] = useState(todayParts.month);
  const [selectedDayKey, setSelectedDayKey] = useState(todayKey);
  const [includePast, setIncludePast] = useState(false);
  const [agendaMonthsAhead, setAgendaMonthsAhead] = useState(6);
  const [agendaMonthsBack, setAgendaMonthsBack] = useState(3);

  const agendaWindow = useMemo(
    () => caldavWindowForAgenda(todayKey, includePast, agendaMonthsAhead, agendaMonthsBack),
    [todayKey, includePast, agendaMonthsAhead, agendaMonthsBack],
  );

  const caldavWindow = useMemo(() => {
    if (mode === "week") return caldavWindowForWeek(selectedDayKey);
    if (mode === "agenda") return agendaWindow;
    return caldavWindowForAnchor(viewYear, viewMonth);
  }, [mode, selectedDayKey, agendaWindow, viewYear, viewMonth]);

  const invites = useQuery({
    queryKey: ["invites", account ?? "all"],
    queryFn: () => fetchInvites(account),
  });
  const events = useQuery({
    queryKey: ["calendar-events", account ?? "all"],
    queryFn: () => fetchCalendarEvents(account),
  });
  const caldav = useQuery({
    queryKey: ["caldav-status"],
    queryFn: fetchCalDavStatus,
  });
  const caldavEvents = useQuery({
    queryKey: ["caldav-events", caldavWindow.startUtc, caldavWindow.endUtc],
    queryFn: () =>
      fetchCalDavEvents({
        startUtc: caldavWindow.startUtc,
        endUtc: caldavWindow.endUtc,
        limit: 500,
      }),
    enabled: caldav.data?.connected !== false,
  });

  const caldavConnected = Boolean(caldav.data?.connected || caldavEvents.data?.connected);
  const caldavHost = caldav.data?.host ?? caldavEvents.data?.host ?? null;

  const onCalDavChanged = async () => {
    await Promise.all([
      queryClient.invalidateQueries({ queryKey: ["calendar-events"] }),
      queryClient.invalidateQueries({ queryKey: ["caldav-status"] }),
      queryClient.invalidateQueries({ queryKey: ["caldav-events"] }),
    ]);
  };

  const refreshAll = () => {
    void Promise.all([
      invites.refetch(),
      events.refetch(),
      caldav.refetch(),
      caldavEvents.refetch(),
    ]);
  };

  const invitesHeld = useHeldPending(invites.isPending);
  const inviteRows = invites.data?.invites ?? [];
  const eventsByMessageId = new Map((events.data ?? []).map((ev) => [ev.message_id, ev]));
  const inviteMessageIds = new Set(inviteRows.map((invite) => invite.message_id));
  const extraEvents = (events.data ?? []).filter((ev) => !inviteMessageIds.has(ev.message_id));
  const { rowProps } = useLitRow([
    ...inviteRows.map((invite) => invite.id),
    ...extraEvents.map((ev) => ev.id),
  ]);

  const allItems = useMemo(
    () =>
      buildCalendarItems({
        invites: invites.data?.invites ?? [],
        detectedEvents: events.data ?? [],
        caldavEvents: caldavEvents.data?.events ?? [],
        caldavHost,
      }),
    [invites.data?.invites, events.data, caldavEvents.data?.events, caldavHost],
  );

  const visibleItems = useMemo(() => {
    if (sourceFilter === "all") return allItems;
    if (sourceFilter === "caldav") {
      return allItems.filter((item) => item.source === "caldav" || item.syncedToCalDav);
    }
    return allItems.filter((item) => item.source === sourceFilter);
  }, [allItems, sourceFilter]);

  const rsvpPending = useInviteRsvp((state) => state.pending);
  const rsvpSending = useInviteRsvp((state) => state.sending);

  const calendarActions: CalendarEventActions = {
    caldavConnected,
    isRsvpBusy: (messageId: string) =>
      Boolean(rsvpPending[messageId] || rsvpSending[messageId]),
    onRespondInvite: (item: CalendarItem, action: InviteAction) => {
      if (!item.messageId) return;
      if (rsvpPending[item.messageId] || rsvpSending[item.messageId]) return;
      respondToInvite(item.messageId, action);
    },
    onCommentInvite: (item: CalendarItem, action: InviteAction) => {
      if (item.messageId) {
        openInviteComment(item.messageId, action);
      }
    },
    onPushCalDav: (messageId: string) => {
      void runCalDavPush(messageId, onCalDavChanged);
    },
    onDeleteCalDav: (messageId: string) => {
      void runCalDavDelete(messageId, onCalDavChanged);
    },
    onDownloadIcs: handleDownloadIcs,
  };

  const handleSelectDay = (dayKey: string) => {
    setSelectedDayKey(dayKey);
    const parts = parseDayKey(dayKey);
    if (parts) {
      setViewYear(parts.year);
      setViewMonth(parts.month);
    }
  };

  const handlePrevMonth = () => {
    const next = shiftMonth(viewYear, viewMonth, -1);
    setViewYear(next.year);
    setViewMonth(next.month);
  };

  const handleNextMonth = () => {
    const next = shiftMonth(viewYear, viewMonth, 1);
    setViewYear(next.year);
    setViewMonth(next.month);
  };

  const handlePrevWeek = () => {
    handleSelectDay(shiftDayKey(selectedDayKey, -7));
  };

  const handleNextWeek = () => {
    handleSelectDay(shiftDayKey(selectedDayKey, 7));
  };

  const handleToday = () => {
    setSelectedDayKey(todayKey);
    setViewYear(todayParts.year);
    setViewMonth(todayParts.month);
  };

  const isInitialLoading =
    (invites.isPending || invitesHeld) &&
    events.isPending &&
    (caldavEvents.isPending || !caldavConnected);

  const isRefreshing =
    invites.isFetching || events.isFetching || caldavEvents.isFetching;

  const description = caldavConnected && caldavHost
    ? `Calendar events from ${caldavHost}, mail invites, and dated bookings across accounts.`
    : "Calendar invites and dated bookings found in your mail, across accounts.";

  return (
    <Page
      title="Calendar"
      description={description}
      tabs={
        <Segmented
          label="Calendar view"
          value={mode}
          options={VIEW_OPTIONS}
          onChange={(next) => setMode(next as CalendarMode)}
        />
      }
      toolbar={
        mode !== "invites" ? (
          <div className="flex w-full flex-wrap items-center justify-between gap-2">
            <Segmented
              label="Event source"
              value={sourceFilter}
              options={SOURCE_OPTIONS}
              onChange={(next) => setSourceFilter(next as SourceFilter)}
            />
            {caldavConnected && caldavHost ? (
              <span className="type-caption text-success">
                Connected: {caldavHost}
              </span>
            ) : (
              <span className="type-caption text-text-3">
                CalDAV disconnected
              </span>
            )}
          </div>
        ) : undefined
      }
    >
      {caldavEvents.isError ? (
        <div
          role="status"
          className="mb-4 flex items-center justify-between gap-3 border border-rule bg-card px-3 py-2 text-xs text-text-2"
        >
          <span className="flex items-center gap-2">
            <AlertCircle aria-hidden className="size-4 shrink-0 text-warning" />
            <span>
              Could not load CalDAV events
              {caldavHost ? ` from ${caldavHost}` : ""}:{" "}
              {caldavEvents.error instanceof Error
                ? caldavEvents.error.message
                : String(caldavEvents.error)}
            </span>
          </span>
          <Button
            type="button"
            size="sm"
            variant="outline"
            className="h-6 px-2 text-xs"
            onClick={() => void caldavEvents.refetch()}
          >
            Retry
          </Button>
        </div>
      ) : null}

      {mode !== "invites" && invites.isError ? (
        <div
          role="status"
          className="mb-4 flex items-center justify-between gap-2 border border-rule bg-card px-3 py-2 text-xs text-text-2"
        >
          <span className="flex items-center gap-2">
            <AlertCircle aria-hidden className="size-3.5 shrink-0 text-danger" />
            <span>
              Could not load mail invites:{" "}
              {invites.error instanceof Error ? invites.error.message : String(invites.error)}
            </span>
          </span>
          <Button
            type="button"
            size="sm"
            variant="outline"
            className="h-6 px-2 text-xs"
            onClick={() => void invites.refetch()}
          >
            Retry
          </Button>
        </div>
      ) : null}

      {mode !== "invites" && events.isError ? (
        <div
          role="status"
          className="mb-4 flex items-center justify-between gap-2 border border-rule bg-card px-3 py-2 text-xs text-text-2"
        >
          <span className="flex items-center gap-2">
            <AlertCircle aria-hidden className="size-3.5 shrink-0 text-danger" />
            <span>
              Could not load detected mail events:{" "}
              {events.error instanceof Error ? events.error.message : String(events.error)}
            </span>
          </span>
          <Button
            type="button"
            size="sm"
            variant="outline"
            className="h-6 px-2 text-xs"
            onClick={() => void events.refetch()}
          >
            Retry
          </Button>
        </div>
      ) : null}

      {isInitialLoading ? (
        <PageSkeleton rows={5} label="Loading calendar" />
      ) : mode === "month" ? (
        <MonthCalendarView
          year={viewYear}
          month={viewMonth}
          todayKey={todayKey}
          selectedDayKey={selectedDayKey}
          items={visibleItems}
          actions={calendarActions}
          onSelectDay={handleSelectDay}
          onPrevMonth={handlePrevMonth}
          onNextMonth={handleNextMonth}
          onToday={handleToday}
          onRefresh={refreshAll}
          isRefreshing={isRefreshing}
        />
      ) : mode === "week" ? (
        <WeekCalendarView
          anchorDayKey={selectedDayKey}
          todayKey={todayKey}
          items={visibleItems}
          actions={calendarActions}
          onPrevWeek={handlePrevWeek}
          onNextWeek={handleNextWeek}
          onToday={handleToday}
          onRefresh={refreshAll}
          isRefreshing={isRefreshing}
        />
      ) : mode === "agenda" ? (
        <AgendaCalendarView
          todayKey={todayKey}
          items={visibleItems}
          includePast={includePast}
          rangeLabel={agendaWindow.rangeLabel}
          onTogglePast={() => setIncludePast((prev) => !prev)}
          onLoadMoreFuture={() => setAgendaMonthsAhead((prev) => prev + 3)}
          onLoadEarlierPast={() => setAgendaMonthsBack((prev) => prev + 3)}
          actions={calendarActions}
        />
      ) : invites.isPending || invitesHeld ? (
        <PageSkeleton rows={4} label="Loading invites" />
      ) : invites.isError ? (
        <PageError
          title="Invites unavailable"
          error={invites.error}
          onRetry={() => void invites.refetch()}
        />
      ) : inviteRows.length === 0 && extraEvents.length === 0 && events.isPending ? (
        <PageSkeleton rows={4} label="Loading detected events" />
      ) : inviteRows.length === 0 && events.isError ? (
        <PageError
          title="Detected events unavailable"
          error={events.error}
          onRetry={() => void events.refetch()}
        />
      ) : inviteRows.length === 0 && extraEvents.length === 0 ? (
        <PageEmpty
          title="No calendar invites"
          body="Invites and dated bookings in synced mail show up here, ready to accept, decline, or export."
        />
      ) : (
        <div className="space-y-6">
          {inviteRows.length > 0 ? (
            <ul aria-label="Calendar invites">
              {inviteRows.map((invite) => (
                <InviteRow
                  key={invite.id}
                  invite={invite}
                  rowProps={rowProps(invite.id)}
                  caldavConnected={caldavConnected}
                  syncedToCalDav={Boolean(eventsByMessageId.get(invite.message_id)?.caldav_href)}
                  onCalDavChanged={onCalDavChanged}
                />
              ))}
            </ul>
          ) : null}
          {extraEvents.length > 0 || events.isError || events.isPending ? (
            <section aria-label="Detected events" className="space-y-2">
              <h2 className="px-2 text-xs font-medium uppercase tracking-wide text-text-3">
                Detected events
              </h2>
              {events.isError ? (
                <PageError
                  title="Detected events unavailable"
                  error={events.error}
                  onRetry={() => void events.refetch()}
                />
              ) : events.isPending && extraEvents.length === 0 ? (
                <PageSkeleton rows={2} label="Loading detected events" />
              ) : (
                <ul aria-label="Detected calendar events">
                  {extraEvents.map((event) => (
                    <EventRow
                      key={event.id}
                      event={event}
                      rowProps={rowProps(event.id)}
                      caldavConnected={caldavConnected}
                      onCalDavChanged={onCalDavChanged}
                    />
                  ))}
                </ul>
              )}
            </section>
          ) : null}
        </div>
      )}
    </Page>
  );
}
