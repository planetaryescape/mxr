import { useQuery, useQueryClient } from "@tanstack/react-query";
import {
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
  fetchCalDavStatus,
  fetchCalendarEvents,
  fetchInvites,
  pushCalendarEventCalDav,
  type CalendarEventData,
  type CalendarInviteData,
} from "./api";
import { Page } from "@/components/Page";
import { PageEmpty, PageError, PageSkeleton } from "@/components/PageParts";
import { Row, RowVerb } from "@/components/Row";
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

export function InvitesRoute() {
  const queryClient = useQueryClient();
  const account = useUiPrefs((s) => s.accountScope) ?? undefined;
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
  const caldavConnected = Boolean(caldav.data?.connected);
  const onCalDavChanged = async () => {
    await Promise.all([
      queryClient.invalidateQueries({ queryKey: ["calendar-events"] }),
      queryClient.invalidateQueries({ queryKey: ["caldav-status"] }),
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

  return (
    <Page
      title="Invites"
      description="Calendar invites and dated events found in your mail, across accounts. RSVPs send after a short undo window."
    >
      {invites.isPending || invitesHeld ? (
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
              <h2 className="text-xs font-medium uppercase tracking-wide text-text-3 px-2">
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
