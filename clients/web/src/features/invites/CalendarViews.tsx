import {
  Calendar,
  CalendarPlus,
  Check,
  ChevronLeft,
  ChevronRight,
  Clock,
  Download,
  ExternalLink,
  HelpCircle,
  Mail,
  MapPin,
  RefreshCw,
  Trash2,
  User,
  X,
} from "lucide-react";
import { Link } from "@tanstack/react-router";

import { Button } from "@/components/ui/button";
import { cn } from "@/lib/utils";
import type { InviteAction } from "@/features/invites/useInviteResponse";
import {
  buildMonthGrid,
  buildWeekDays,
  formatDayHeading,
  formatMonthHeading,
  groupAgendaItems,
  itemsForDay,
  parseDayKey,
  type CalendarItem,
  type CalendarSource,
} from "./calendarModel";

const WEEKDAY_LABELS = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"] as const;

const SOURCE_LABELS: Record<CalendarSource, string> = {
  caldav: "CalDAV",
  invite: "Invite",
  detected: "From mail",
};

function sourceChipClasses(source: CalendarSource, cancelled: boolean): string {
  if (cancelled) return "border border-rule bg-transparent text-text-3 line-through";
  switch (source) {
    case "caldav":
      return "bg-signal-soft text-text-1";
    case "invite":
      return "bg-ink-lamp text-text-1";
    case "detected":
      return "border border-rule bg-card text-text-2";
  }
}

export interface CalendarEventActions {
  caldavConnected: boolean;
  isRsvpBusy: (messageId: string) => boolean;
  onRespondInvite: (item: CalendarItem, action: InviteAction) => void;
  onCommentInvite: (item: CalendarItem, action: InviteAction) => void;
  onPushCalDav: (messageId: string) => void;
  onDeleteCalDav: (messageId: string) => void;
  onDownloadIcs: (messageId: string) => void;
}

function EventCard({ item, actions }: { item: CalendarItem; actions: CalendarEventActions }) {
  const isInvite = item.source === "invite" && item.invite !== null;
  const rsvpBusy = Boolean(item.messageId && actions.isRsvpBusy(item.messageId));
  const canExport = Boolean(item.messageId);
  const canPushCalDav = actions.caldavConnected && Boolean(item.messageId);
  const canDeleteCalDav =
    actions.caldavConnected && Boolean(item.messageId) && item.hasCalDavWritebackLink;

  return (
    <article className="border border-rule bg-card p-3">
      <div className="flex items-start justify-between gap-2">
        <div className="min-w-0 flex-1">
          <div className="flex flex-wrap items-center gap-1.5">
            <span
              className={cn(
                "type-caption inline-flex items-center px-1.5 py-0.5",
                sourceChipClasses(item.source, item.cancelled),
              )}
            >
              {item.source === "caldav" && item.caldavHost
                ? item.caldavHost
                : SOURCE_LABELS[item.source]}
            </span>
            {item.syncedToCalDav && item.source !== "caldav" ? (
              <span className="type-caption text-success">In CalDAV</span>
            ) : null}
            {item.statusLabel && item.source !== "caldav" ? (
              <span className={cn("type-caption", item.cancelled ? "text-danger" : "text-text-3")}>
                {item.statusLabel}
              </span>
            ) : null}
          </div>
          <h3
            className={cn(
              "type-body mt-1 font-medium text-text-1",
              item.cancelled && "line-through text-text-3",
            )}
          >
            {item.title}
          </h3>
        </div>
      </div>

      <dl className="type-caption mt-2 space-y-1 text-text-2">
        <div className="flex items-center gap-1.5">
          <Clock aria-hidden className="size-3.5 shrink-0 text-text-3" />
          <dt className="sr-only">Time</dt>
          <dd>{item.timeLabel}</dd>
        </div>
        {item.location ? (
          <div className="flex items-center gap-1.5">
            <MapPin aria-hidden className="size-3.5 shrink-0 text-text-3" />
            <dt className="sr-only">Location</dt>
            <dd className="min-w-0 truncate">{item.location}</dd>
          </div>
        ) : null}
        {item.organizer ? (
          <div className="flex items-center gap-1.5">
            <User aria-hidden className="size-3.5 shrink-0 text-text-3" />
            <dt className="sr-only">Organizer</dt>
            <dd className="min-w-0 truncate">{item.organizer}</dd>
          </div>
        ) : null}
      </dl>

      {item.description ? (
        <p className="type-caption mt-2 line-clamp-3 whitespace-pre-line text-text-3">
          {item.description}
        </p>
      ) : null}

      <div className="mt-3 flex flex-wrap items-center gap-1.5">
        {isInvite && !item.cancelled ? (
          <>
            <Button
              type="button"
              size="sm"
              variant={item.viewerPartstat === "accepted" ? "default" : "outline"}
              className="h-7 px-2 text-xs"
              disabled={rsvpBusy}
              onClick={() => actions.onRespondInvite(item, "accept")}
            >
              <Check aria-hidden className="mr-1 size-3" />
              Accept
            </Button>
            <Button
              type="button"
              size="sm"
              variant={item.viewerPartstat === "tentative" ? "default" : "outline"}
              className="h-7 px-2 text-xs"
              disabled={rsvpBusy}
              onClick={() => actions.onRespondInvite(item, "tentative")}
            >
              <HelpCircle aria-hidden className="mr-1 size-3" />
              Maybe
            </Button>
            <Button
              type="button"
              size="sm"
              variant={item.viewerPartstat === "declined" ? "default" : "outline"}
              className="h-7 px-2 text-xs"
              disabled={rsvpBusy}
              onClick={() => actions.onRespondInvite(item, "decline")}
            >
              <X aria-hidden className="mr-1 size-3" />
              Decline
            </Button>
          </>
        ) : null}
        {canPushCalDav && item.messageId ? (
          <Button
            type="button"
            size="sm"
            variant="outline"
            className="h-7 px-2 text-xs"
            onClick={() => actions.onPushCalDav(item.messageId!)}
          >
            <CalendarPlus aria-hidden className="mr-1 size-3" />
            {item.syncedToCalDav ? "Update CalDAV" : "Push to CalDAV"}
          </Button>
        ) : null}
        {canDeleteCalDav && item.messageId ? (
          <Button
            type="button"
            size="sm"
            variant="outline"
            className="h-7 px-2 text-xs"
            onClick={() => actions.onDeleteCalDav(item.messageId!)}
          >
            <Trash2 aria-hidden className="mr-1 size-3" />
            Remove CalDAV
          </Button>
        ) : null}
        {canExport && item.messageId ? (
          <Button
            type="button"
            size="sm"
            variant="outline"
            className="h-7 px-2 text-xs"
            onClick={() => actions.onDownloadIcs(item.messageId!)}
          >
            <Download aria-hidden className="mr-1 size-3" />
            .ics
          </Button>
        ) : null}
        {item.threadId ? (
          <Link
            to="/messages/$threadId"
            params={{ threadId: item.threadId }}
            className="type-caption inline-flex h-7 items-center gap-1 border border-rule px-2 text-text-2 hover:bg-ink-lamp hover:text-text-1 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-signal"
          >
            <Mail aria-hidden className="size-3" />
            Open email
          </Link>
        ) : null}
      </div>
    </article>
  );
}

export function MonthCalendarView({
  year,
  month,
  todayKey,
  selectedDayKey,
  items,
  actions,
  onSelectDay,
  onPrevMonth,
  onNextMonth,
  onToday,
  onRefresh,
  isRefreshing,
}: {
  year: number;
  month: number;
  todayKey: string;
  selectedDayKey: string;
  items: CalendarItem[];
  actions: CalendarEventActions;
  onSelectDay: (dayKey: string) => void;
  onPrevMonth: () => void;
  onNextMonth: () => void;
  onToday: () => void;
  onRefresh: () => void;
  isRefreshing: boolean;
}) {
  const cells = buildMonthGrid(year, month, todayKey);
  const selectedItems = itemsForDay(items, selectedDayKey);

  return (
    <div className="space-y-4">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex items-center gap-2">
          <h2 className="type-heading text-text-1">{formatMonthHeading(year, month)}</h2>
          <div className="inline-flex items-center border border-rule">
            <button
              type="button"
              aria-label="Previous month"
              onClick={onPrevMonth}
              className="inline-flex h-7 w-7 items-center justify-center text-text-2 hover:bg-ink-lamp hover:text-text-1 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-signal"
            >
              <ChevronLeft aria-hidden className="size-4" />
            </button>
            <button
              type="button"
              onClick={onToday}
              className="type-caption h-7 border-x border-rule px-2.5 text-text-2 hover:bg-ink-lamp hover:text-text-1 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-signal"
            >
              Today
            </button>
            <button
              type="button"
              aria-label="Next month"
              onClick={onNextMonth}
              className="inline-flex h-7 w-7 items-center justify-center text-text-2 hover:bg-ink-lamp hover:text-text-1 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-signal"
            >
              <ChevronRight aria-hidden className="size-4" />
            </button>
          </div>
        </div>
        <Button
          type="button"
          size="sm"
          variant="outline"
          className="h-7 gap-1.5 px-2.5 text-xs"
          onClick={onRefresh}
          disabled={isRefreshing}
        >
          <RefreshCw aria-hidden className={cn("size-3.5", isRefreshing && "animate-spin")} />
          Refresh
        </Button>
      </div>

      <div className="grid gap-5 lg:grid-cols-[minmax(0,1fr)_22rem]">
        <div className="min-w-0 border border-rule">
          <div className="grid grid-cols-7 border-b border-rule bg-card">
            {WEEKDAY_LABELS.map((day) => (
              <div
                key={day}
                className="type-caption px-2 py-1.5 text-center font-medium text-text-3"
              >
                {day}
              </div>
            ))}
          </div>
          <div className="grid grid-cols-7">
            {cells.map((cell) => {
              const dayEvents = itemsForDay(items, cell.dayKey);
              const isSelected = cell.dayKey === selectedDayKey;
              const heading = formatDayHeading(cell.dayKey, todayKey);
              const dayLabel = heading.includes(String(cell.day))
                ? heading
                : `${cell.day}, ${heading}`;
              return (
                <button
                  key={cell.dayKey}
                  type="button"
                  aria-pressed={isSelected}
                  aria-label={`${dayLabel}, ${dayEvents.length} event${dayEvents.length === 1 ? "" : "s"}`}
                  onClick={() => onSelectDay(cell.dayKey)}
                  className={cn(
                    "flex min-h-24 flex-col items-stretch border-b border-r border-rule p-1.5 text-left align-top focus-visible:z-10 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-signal",
                    !cell.inCurrentMonth && "bg-background/60 text-text-3",
                    isSelected && "bg-signal-soft/40",
                    !isSelected && "hover:bg-ink-lamp/60",
                  )}
                >
                  <div className="flex items-center justify-between gap-1">
                    <span
                      className={cn(
                        "type-caption inline-flex h-6 min-w-6 items-center justify-center px-1 tabular-nums",
                        cell.isToday && "bg-signal text-background font-semibold",
                        !cell.isToday && cell.inCurrentMonth && "text-text-1",
                        !cell.isToday && !cell.inCurrentMonth && "text-text-3",
                      )}
                    >
                      {cell.day}
                    </span>
                    {dayEvents.length > 3 ? (
                      <span aria-hidden="true" className="type-caption text-text-3">
                        +{dayEvents.length - 3}
                      </span>
                    ) : null}
                  </div>
                  <div aria-hidden="true" className="mt-1 space-y-0.5">
                    {dayEvents.slice(0, 3).map((ev) => (
                      <div
                        key={ev.id}
                        className={cn(
                          "truncate px-1 py-0.5 text-xs leading-tight",
                          sourceChipClasses(ev.source, ev.cancelled),
                        )}
                      >
                        {ev.allDay ? ev.title : `${ev.timeLabel.split(" to ")[0]} ${ev.title}`}
                      </div>
                    ))}
                  </div>
                </button>
              );
            })}
          </div>
        </div>

        <aside aria-label="Selected day schedule" className="min-w-0 space-y-3">
          <div className="flex items-baseline justify-between border-b border-rule pb-2">
            <h3 className="type-body font-medium text-text-1">
              {formatDayHeading(selectedDayKey, todayKey)}
            </h3>
            <span className="type-caption text-text-3">
              {selectedItems.length} {selectedItems.length === 1 ? "event" : "events"}
            </span>
          </div>
          {selectedItems.length === 0 ? (
            <div className="border border-dashed border-rule p-4 text-center">
              <Calendar aria-hidden className="mx-auto size-5 text-text-3" />
              <p className="type-caption mt-2 text-text-3">No events on this day.</p>
            </div>
          ) : (
            <ul className="space-y-2.5">
              {selectedItems.map((item) => (
                <li key={item.id}>
                  <EventCard item={item} actions={actions} />
                </li>
              ))}
            </ul>
          )}
        </aside>
      </div>
    </div>
  );
}

export function WeekCalendarView({
  anchorDayKey,
  todayKey,
  items,
  actions,
  onPrevWeek,
  onNextWeek,
  onToday,
  onRefresh,
  isRefreshing,
}: {
  anchorDayKey: string;
  todayKey: string;
  items: CalendarItem[];
  actions: CalendarEventActions;
  onPrevWeek: () => void;
  onNextWeek: () => void;
  onToday: () => void;
  onRefresh: () => void;
  isRefreshing: boolean;
}) {
  const days = buildWeekDays(anchorDayKey, todayKey);
  const first = days[0];
  const last = days[days.length - 1];
  const rangeLabel =
    first && last
      ? `${formatDayHeading(first.dayKey, todayKey)} to ${formatDayHeading(last.dayKey, todayKey)}`
      : "";

  return (
    <div className="space-y-4">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex items-center gap-2">
          <h2 className="type-heading text-text-1">{rangeLabel}</h2>
          <div className="inline-flex items-center border border-rule">
            <button
              type="button"
              aria-label="Previous week"
              onClick={onPrevWeek}
              className="inline-flex h-7 w-7 items-center justify-center text-text-2 hover:bg-ink-lamp hover:text-text-1 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-signal"
            >
              <ChevronLeft aria-hidden className="size-4" />
            </button>
            <button
              type="button"
              onClick={onToday}
              className="type-caption h-7 border-x border-rule px-2.5 text-text-2 hover:bg-ink-lamp hover:text-text-1 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-signal"
            >
              Today
            </button>
            <button
              type="button"
              aria-label="Next week"
              onClick={onNextWeek}
              className="inline-flex h-7 w-7 items-center justify-center text-text-2 hover:bg-ink-lamp hover:text-text-1 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-signal"
            >
              <ChevronRight aria-hidden className="size-4" />
            </button>
          </div>
        </div>
        <Button
          type="button"
          size="sm"
          variant="outline"
          className="h-7 gap-1.5 px-2.5 text-xs"
          onClick={onRefresh}
          disabled={isRefreshing}
        >
          <RefreshCw aria-hidden className={cn("size-3.5", isRefreshing && "animate-spin")} />
          Refresh
        </Button>
      </div>

      <div className="grid gap-3 md:grid-cols-2 lg:grid-cols-7">
        {days.map((day, idx) => {
          const dayItems = itemsForDay(items, day.dayKey);
          const parts = parseDayKey(day.dayKey);
          return (
            <section
              key={day.dayKey}
              className={cn(
                "min-w-0 border border-rule bg-card/40 p-2.5",
                day.isToday && "border-signal",
              )}
            >
              <header className="mb-2 flex items-baseline justify-between border-b border-rule pb-1.5">
                <span className="type-caption font-medium text-text-3">{WEEKDAY_LABELS[idx]}</span>
                <span
                  className={cn(
                    "type-caption tabular-nums",
                    day.isToday ? "font-semibold text-signal" : "text-text-1",
                  )}
                >
                  {parts ? `${parts.day}` : day.dayKey}
                </span>
              </header>
              {dayItems.length === 0 ? (
                <p className="type-caption text-text-3">Clear</p>
              ) : (
                <ul className="space-y-2">
                  {dayItems.map((item) => (
                    <li key={item.id} className="min-w-0">
                      <div
                        className={cn(
                          "p-1.5 text-xs",
                          sourceChipClasses(item.source, item.cancelled),
                        )}
                      >
                        <div className="font-medium leading-snug">{item.title}</div>
                        <div className="mt-0.5 opacity-80">{item.timeLabel}</div>
                        {item.location ? (
                          <div className="mt-0.5 truncate opacity-75">{item.location}</div>
                        ) : null}
                        {item.threadId || item.messageId ? (
                          <div className="mt-1 flex flex-wrap items-center gap-2">
                            {item.threadId ? (
                              <Link
                                to="/messages/$threadId"
                                params={{ threadId: item.threadId }}
                                className="inline-flex items-center gap-1 underline opacity-80 hover:opacity-100"
                              >
                                <ExternalLink aria-hidden className="size-3" />
                                Email
                              </Link>
                            ) : null}
                            {item.messageId ? (
                              <button
                                type="button"
                                onClick={() => actions.onDownloadIcs(item.messageId!)}
                                className="inline-flex items-center gap-1 underline opacity-80 hover:opacity-100"
                              >
                                <Download aria-hidden className="size-3" />
                                .ics
                              </button>
                            ) : null}
                          </div>
                        ) : null}
                      </div>
                    </li>
                  ))}
                </ul>
              )}
            </section>
          );
        })}
      </div>
    </div>
  );
}

export function AgendaCalendarView({
  todayKey,
  items,
  includePast,
  rangeLabel,
  onTogglePast,
  onLoadMoreFuture,
  onLoadEarlierPast,
  actions,
}: {
  todayKey: string;
  items: CalendarItem[];
  includePast: boolean;
  rangeLabel: string;
  onTogglePast: () => void;
  onLoadMoreFuture: () => void;
  onLoadEarlierPast: () => void;
  actions: CalendarEventActions;
}) {
  const groups = groupAgendaItems(items, todayKey, includePast);

  return (
    <div className="space-y-4">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <p className="type-caption text-text-3">
          {includePast ? "Past and upcoming" : "Upcoming"} · CalDAV range: {rangeLabel}
        </p>
        <div className="flex flex-wrap items-center gap-1.5">
          {includePast ? (
            <Button
              type="button"
              size="sm"
              variant="outline"
              className="h-7 px-2.5 text-xs"
              onClick={onLoadEarlierPast}
            >
              Load earlier
            </Button>
          ) : null}
          <Button
            type="button"
            size="sm"
            variant="outline"
            className="h-7 px-2.5 text-xs"
            onClick={onTogglePast}
          >
            {includePast ? "Hide past events" : "Show past events"}
          </Button>
          <Button
            type="button"
            size="sm"
            variant="outline"
            className="h-7 px-2.5 text-xs"
            onClick={onLoadMoreFuture}
          >
            Load +3 months
          </Button>
        </div>
      </div>

      {groups.length === 0 ? (
        <div className="border border-dashed border-rule p-6 text-center">
          <Calendar aria-hidden className="mx-auto size-5 text-text-3" />
          <p className="type-body mt-2 text-text-2">No upcoming events in this view.</p>
          {!includePast && items.length > 0 ? (
            <Button
              type="button"
              size="sm"
              variant="outline"
              className="mt-3 h-7 px-2.5 text-xs"
              onClick={onTogglePast}
            >
              Show past events
            </Button>
          ) : null}
        </div>
      ) : (
        <div className="space-y-5">
          {groups.map((group) => (
            <section key={group.dayKey ?? "undated"} className="space-y-2">
              <h2
                className={cn(
                  "type-caption border-b border-rule pb-1 font-medium uppercase tracking-wide",
                  group.isToday ? "text-signal" : "text-text-3",
                )}
              >
                {group.label}
              </h2>
              <ul className="space-y-2.5">
                {group.items.map((item) => (
                  <li key={item.id}>
                    <EventCard item={item} actions={actions} />
                  </li>
                ))}
              </ul>
            </section>
          ))}
        </div>
      )}
    </div>
  );
}
