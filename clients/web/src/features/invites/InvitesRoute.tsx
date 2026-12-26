import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useNavigate } from "@tanstack/react-router";
import {
  Calendar,
  CalendarDays,
  CalendarPlus,
  Check,
  Download,
  HelpCircle,
  MoreHorizontal,
  Trash2,
  X,
} from "lucide-react";
import { useState } from "react";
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
import { Details } from "@/components/Details";
import { Page } from "@/components/Page";
import { PageEmpty, PageError, PageSkeleton } from "@/components/PageParts";
import { Row, RowVerb } from "@/components/Row";
import { SectionHeading } from "@/components/SectionHeading";
import { useLitRow, type LitRowProps } from "@/components/useLitRow";
import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from "@/components/ui/alert-dialog";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { formatDay, formatDayTime, formatTime, parseCalendarDate } from "@/lib/format";
import { cn } from "@/lib/utils";
import type { CalendarMetadataView, CalendarPartstatView } from "@/features/mailbox/types";
import {
  openInviteComment,
  useInviteResponse,
  type InviteAction,
} from "@/features/invites/useInviteResponse";
import { useUiPrefs } from "@/state/uiPrefsStore";
import { useHeldPending } from "@/hooks/useDelayedPending";
import { SINGLE_PANE_QUERY, useMediaQuery } from "@/hooks/useMediaQuery";

const PARTSTAT_LABELS: Record<CalendarPartstatView, string> = {
  accepted: "Accepted",
  tentative: "Maybe",
  declined: "Declined",
  needs_action: "Not answered",
  delegated: "Passed on",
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

function utcDay(date: Date): Date {
  return new Date(date.getUTCFullYear(), date.getUTCMonth(), date.getUTCDate());
}

function formatAllDayRange(startDate: Date, endDate: Date | null): string {
  const start = formatDay(utcDay(startDate));
  if (!endDate) return start;
  const lastDay = new Date(Math.max(startDate.getTime(), endDate.getTime() - 86_400_000));
  const end = formatDay(utcDay(lastDay));
  return end === start ? start : `${start} to ${end}`;
}

function formatRange(startDate: Date, endDate: Date | null): string {
  const start = formatDayTime(startDate);
  if (!endDate) return start;
  return startDate.toDateString() === endDate.toDateString()
    ? `${start} to ${formatTime(endDate)}`
    : `${start} to ${formatDayTime(endDate)}`;
}

function handleDownloadIcs(messageId: string): void {
  void downloadCalendarIcs(messageId).catch((error: unknown) => {
    const description = error instanceof Error ? error.message : String(error);
    toast.error("Couldn't download the calendar file", { description });
  });
}

interface CalendarChange {
  kind: "add" | "update" | "remove";
  title: string;
  target: string;
  warnings: string[];
  messageId: string;
}

const CHANGE_WORDS = {
  add: {
    ask: "Add this to your calendar?",
    verb: "Add to calendar",
    done: "Added to your calendar",
  },
  update: {
    ask: "Update this in your calendar?",
    verb: "Update",
    done: "Updated in your calendar",
  },
  remove: {
    ask: "Remove this from your calendar?",
    verb: "Remove",
    done: "Removed from your calendar",
  },
} as const;

function calendarFailed(error: unknown) {
  toast.error("Couldn't change your calendar", {
    description: error instanceof Error ? error.message : String(error),
  });
}

async function previewCalendarChange(messageId: string, remove: boolean): Promise<CalendarChange> {
  if (remove) {
    const preview = await deleteCalendarEventCalDav(messageId, { dryRun: true });
    return {
      kind: "remove",
      title: preview.title,
      target: preview.target_url,
      warnings: [],
      messageId,
    };
  }
  const preview = await pushCalendarEventCalDav(messageId, { dryRun: true });
  return {
    kind: preview.action === "update" ? "update" : "add",
    title: preview.title,
    target: preview.target_url,
    warnings: preview.warnings ?? [],
    messageId,
  };
}

async function applyCalendarChange(change: CalendarChange): Promise<void> {
  if (change.kind === "remove")
    await deleteCalendarEventCalDav(change.messageId, { dryRun: false });
  else await pushCalendarEventCalDav(change.messageId, { dryRun: false });
  toast.success(CHANGE_WORDS[change.kind].done, { description: change.title });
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
  if (!startDate) return endRaw ? `${startRaw} to ${endRaw}` : startRaw;
  if (endRaw && !endDate) return `${formatDayTime(startDate)} to ${endRaw}`;
  return formatRange(startDate, endDate);
}

function organizerText(metadata: CalendarMetadataView): string {
  const org = metadata.organizer;
  if (!org) return "";
  return org.name ? `${org.name} <${org.email}>` : org.email;
}

function InviteRow({
  invite,
  rowProps,
  onOpen,
  caldavConnected,
  syncedToCalDav,
  onCalendarChange,
}: {
  invite: CalendarInviteData;
  rowProps: LitRowProps;
  onOpen: () => void;
  caldavConnected: boolean;
  syncedToCalDav: boolean;
  onCalendarChange: (messageId: string, remove: boolean) => void;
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
  const singlePane = useMediaQuery(SINGLE_PANE_QUERY);
  const actions = showActions ? (
    <div role="group" aria-label="Your answer" className="flex items-center gap-1">
      <RowVerb
        label="Accept"
        short="Accept"
        Icon={singlePane ? undefined : Check}
        className={cn(pendingAction === "accept" && "text-text-1")}
        onClick={() => pendingAction === null && begin("accept")}
      />
      <RowVerb
        label="Maybe"
        short="Maybe"
        Icon={singlePane ? undefined : HelpCircle}
        className={cn(pendingAction === "tentative" && "text-text-1")}
        onClick={() => pendingAction === null && begin("tentative")}
      />
      <RowVerb
        label="Decline"
        short="Decline"
        Icon={singlePane ? undefined : X}
        className={cn(pendingAction === "decline" && "text-text-1")}
        onClick={() => pendingAction === null && begin("decline")}
      />
      <DropdownMenu>
        <DropdownMenuTrigger asChild>
          <Button variant="ghost" size="icon-sm" aria-label="More choices" className="text-text-2">
            <MoreHorizontal className="size-3.5" />
          </Button>
        </DropdownMenuTrigger>
        <DropdownMenuContent align="end">
          <DropdownMenuItem onSelect={() => handleComment("accept")}>
            Accept with a note
          </DropdownMenuItem>
          <DropdownMenuItem onSelect={() => handleComment("tentative")}>
            Maybe with a note
          </DropdownMenuItem>
          <DropdownMenuItem onSelect={() => handleComment("decline")}>
            Decline with a note
          </DropdownMenuItem>
          <DropdownMenuItem onSelect={() => handleDownloadIcs(message_id)}>
            Download calendar file
          </DropdownMenuItem>
          {caldavConnected ? (
            <DropdownMenuItem onSelect={() => onCalendarChange(message_id, false)}>
              {syncedToCalDav ? "Update in calendar" : "Add to calendar"}
            </DropdownMenuItem>
          ) : null}
          {caldavConnected && syncedToCalDav ? (
            <DropdownMenuItem onSelect={() => onCalendarChange(message_id, true)}>
              Remove from calendar
            </DropdownMenuItem>
          ) : null}
        </DropdownMenuContent>
      </DropdownMenu>
    </div>
  ) : (
    <div className="flex items-center gap-1">
      {caldavConnected ? (
        <RowVerb
          label={syncedToCalDav ? "Update in calendar" : "Add to calendar"}
          short={syncedToCalDav ? "Update in calendar" : "Add to calendar"}
          Icon={singlePane ? undefined : CalendarPlus}
          onClick={() => onCalendarChange(message_id, false)}
        />
      ) : null}
      {caldavConnected && syncedToCalDav ? (
        <RowVerb
          label="Remove from calendar"
          short="Remove from calendar"
          Icon={singlePane ? undefined : Trash2}
          onClick={() => onCalendarChange(message_id, true)}
        />
      ) : null}
      <RowVerb
        label="Download calendar file"
        short="Download calendar file"
        Icon={singlePane ? undefined : Download}
        onClick={() => handleDownloadIcs(message_id)}
      />
    </div>
  );
  return (
    <Row
      accountId={invite.account_id}
      {...rowProps}
      onClick={onOpen}
      lead={<Calendar aria-hidden className="size-4 text-text-3" />}
      primary={
        <span className={cancelled ? "line-through text-text-3" : undefined}>
          {metadata.summary || "(no title)"}
        </span>
      }
      secondary={secondary || undefined}
      trail={
        <span className="flex items-center gap-2">
          {syncedToCalDav ? <span className="text-text-2">In your calendar</span> : null}
          {cancelled ? (
            <span className="text-danger">Cancelled</span>
          ) : metadata.is_update ? (
            <span className="text-cue">Updated</span>
          ) : viewerPartstat && !showActions ? (
            <span className="text-text-2">{PARTSTAT_LABELS[viewerPartstat]}</span>
          ) : null}
        </span>
      }
      verbs={singlePane ? undefined : actions}
      hint={
        singlePane && rowProps.lit && actions ? (
          <div className="type-body flex flex-wrap items-center gap-x-2 px-3 text-text-2">
            {actions}
          </div>
        ) : undefined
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
  rsvp_reply: "Answered",
};

function eventWhenText(event: CalendarEventData): string {
  if (typeof event.starts_at_utc === "number") {
    const startDate = new Date(event.starts_at_utc * 1000);
    const endDate =
      typeof event.ends_at_utc === "number" ? new Date(event.ends_at_utc * 1000) : null;
    if (event.all_day) {
      return formatAllDayRange(startDate, endDate);
    }
    return formatRange(startDate, endDate);
  }
  if (event.starts_at_text && event.ends_at_text) {
    return `${event.starts_at_text} to ${event.ends_at_text}`;
  }
  return event.starts_at_text || "";
}

function EventRow({
  event,
  rowProps,
  onOpen,
  caldavConnected,
  onCalendarChange,
}: {
  event: CalendarEventData;
  rowProps: LitRowProps;
  onOpen: () => void;
  caldavConnected: boolean;
  onCalendarChange: (messageId: string, remove: boolean) => void;
}) {
  const cancelled = event.stage === "cancelled";
  const kindLabel = EVENT_KIND_LABELS[event.event_kind] ?? event.event_kind;
  const stageLabel = EVENT_STAGE_LABELS[event.stage] ?? event.stage;
  const syncedToCalDav = Boolean(event.caldav_href);
  const canExport = typeof event.starts_at_utc === "number";
  const secondary = [
    kindLabel,
    eventWhenText(event) || "No date given",
    event.location_or_url,
    event.organizer,
    event.confirmation_ref ? `Ref ${event.confirmation_ref}` : null,
  ]
    .filter(Boolean)
    .join(" · ");

  const singlePane = useMediaQuery(SINGLE_PANE_QUERY);
  const actions =
    canExport || syncedToCalDav ? (
      <div className="flex items-center gap-1">
        {caldavConnected && canExport ? (
          <RowVerb
            label={syncedToCalDav ? "Update in calendar" : "Add to calendar"}
            short={syncedToCalDav ? "Update in calendar" : "Add to calendar"}
            Icon={singlePane ? undefined : CalendarPlus}
            onClick={() => onCalendarChange(event.message_id, false)}
          />
        ) : null}
        {caldavConnected && syncedToCalDav ? (
          <RowVerb
            label="Remove from calendar"
            short="Remove from calendar"
            Icon={singlePane ? undefined : Trash2}
            onClick={() => onCalendarChange(event.message_id, true)}
          />
        ) : null}
        {canExport ? (
          <RowVerb
            label="Download calendar file"
            short="Download calendar file"
            Icon={singlePane ? undefined : Download}
            onClick={() => handleDownloadIcs(event.message_id)}
          />
        ) : null}
      </div>
    ) : undefined;
  return (
    <Row
      accountId={event.account_id}
      {...rowProps}
      onClick={onOpen}
      lead={<Calendar aria-hidden className="size-4 text-text-3" />}
      primary={
        <span className={cancelled ? "line-through text-text-3" : undefined}>
          {event.title || "(no title)"}
        </span>
      }
      secondary={secondary || undefined}
      trail={
        <span className="flex items-center gap-2">
          {syncedToCalDav ? <span className="text-text-2">In your calendar</span> : null}
          <span
            className={
              cancelled ? "text-danger" : event.stage === "updated" ? "text-cue" : "text-text-2"
            }
          >
            {stageLabel}
          </span>
        </span>
      }
      verbs={singlePane ? undefined : actions}
      hint={
        singlePane && rowProps.lit && actions ? (
          <div className="type-body flex flex-wrap items-center gap-x-2 px-3 text-text-2">
            {actions}
          </div>
        ) : undefined
      }
    />
  );
}

export function InvitesRoute() {
  const queryClient = useQueryClient();
  const navigate = useNavigate();
  const openEmail = (messageId: string) => {
    const threadId = events.data?.find((event) => event.message_id === messageId)?.thread_id;
    if (threadId)
      void navigate({ to: "/m/$mailbox/$threadId", params: { mailbox: "archive", threadId } });
  };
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
  const [change, setChange] = useState<CalendarChange | null>(null);
  const [changing, setChanging] = useState(false);
  const askCalendarChange = (messageId: string, remove: boolean) =>
    void previewCalendarChange(messageId, remove).then(setChange).catch(calendarFailed);
  const confirmCalendarChange = async (confirmed: CalendarChange) => {
    setChanging(true);
    try {
      await applyCalendarChange(confirmed);
      setChange(null);
    } catch (error) {
      calendarFailed(error);
    } finally {
      setChanging(false);
      void queryClient.invalidateQueries({ queryKey: ["calendar-events"] });
      void queryClient.invalidateQueries({ queryKey: ["caldav-status"] });
    }
  };
  const invitesHeld = useHeldPending(invites.isPending);
  const inviteRows = invites.data?.invites ?? [];
  const eventsByMessageId = new Map((events.data ?? []).map((ev) => [ev.message_id, ev]));
  const inviteMessageIds = new Set(inviteRows.map((invite) => invite.message_id));
  const extraEvents = (events.data ?? []).filter((ev) => !inviteMessageIds.has(ev.message_id));
  const listed = [...inviteRows, ...extraEvents];
  const { rowProps } = useLitRow(
    listed.map((row) => row.id),
    (id) => {
      const row = listed.find((item) => item.id === id);
      if (row) openEmail(row.message_id);
    },
  );

  return (
    <Page title="Invites" description="Invitations and dates found in your mail.">
      {invites.isPending || invitesHeld ? (
        <PageSkeleton rows={4} label="Loading invites" />
      ) : invites.isError ? (
        <PageError
          title="Couldn't load your invites"
          error={invites.error}
          onRetry={() => void invites.refetch()}
        />
      ) : inviteRows.length === 0 && extraEvents.length === 0 && events.isPending ? (
        <PageSkeleton rows={4} label="Loading events" />
      ) : inviteRows.length === 0 && events.isError ? (
        <PageError
          title="Couldn't load the events in your mail"
          error={events.error}
          onRetry={() => void events.refetch()}
        />
      ) : inviteRows.length === 0 && extraEvents.length === 0 ? (
        <PageEmpty
          icon={CalendarDays}
          title="No invites"
          body="When somebody invites you to something, or a booking has a date, it appears here."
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
                  onOpen={() => openEmail(invite.message_id)}
                  caldavConnected={caldavConnected}
                  syncedToCalDav={Boolean(eventsByMessageId.get(invite.message_id)?.caldav_href)}
                  onCalendarChange={askCalendarChange}
                />
              ))}
            </ul>
          ) : null}
          {extraEvents.length > 0 || events.isError || events.isPending ? (
            <section aria-label="Found in your mail" className="space-y-2">
              <SectionHeading className="px-2">Found in your mail</SectionHeading>
              {events.isError ? (
                <PageError
                  title="Couldn't load the events in your mail"
                  error={events.error}
                  onRetry={() => void events.refetch()}
                />
              ) : events.isPending && extraEvents.length === 0 ? (
                <PageSkeleton rows={2} label="Loading events" />
              ) : (
                <ul aria-label="Events found in your mail">
                  {extraEvents.map((event) => (
                    <EventRow
                      key={event.id}
                      event={event}
                      rowProps={rowProps(event.id)}
                      onOpen={() => openEmail(event.message_id)}
                      caldavConnected={caldavConnected}
                      onCalendarChange={askCalendarChange}
                    />
                  ))}
                </ul>
              )}
            </section>
          ) : null}
        </div>
      )}
      <AlertDialog open={change !== null} onOpenChange={(open) => !open && setChange(null)}>
        {change ? (
          <AlertDialogContent yesNo>
            <AlertDialogHeader>
              <AlertDialogTitle>{CHANGE_WORDS[change.kind].ask}</AlertDialogTitle>
              <AlertDialogDescription>
                {[change.title, ...change.warnings].join(". ")}
              </AlertDialogDescription>
            </AlertDialogHeader>
            <Details>
              <p className="type-meta break-all text-text-2">{change.target}</p>
            </Details>
            <AlertDialogFooter>
              <AlertDialogCancel disabled={changing}>Cancel</AlertDialogCancel>
              <AlertDialogAction
                variant={change.kind === "remove" ? "destructive" : "default"}
                disabled={changing}
                onClick={(event) => {
                  event.preventDefault();
                  void confirmCalendarChange(change);
                }}
              >
                {CHANGE_WORDS[change.kind].verb}
              </AlertDialogAction>
            </AlertDialogFooter>
          </AlertDialogContent>
        ) : null}
      </AlertDialog>
    </Page>
  );
}
