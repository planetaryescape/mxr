import {
  Action,
  ActionPanel,
  Clipboard,
  Color,
  Icon,
  List,
  Toast,
  showInFinder,
  showToast,
} from "@raycast/api";
import { writeFile } from "node:fs/promises";
import { homedir } from "node:os";
import { basename, join } from "node:path";
import { useState } from "react";
import { getCalendarFeed, getCalendarIcs } from "./bridge/modes";
import type { CalDavEvent, CalendarEvent, CalendarInvite } from "./bridge/types";
import { AccountDropdown } from "./components/AccountDropdown";
import { useAccountBadge } from "./components/accountBadge";
import { useLiveRefresh } from "./components/live";
import { MailLoadError, SearchSection, useMailSearch } from "./components/MailRow";
import { withCommandSession } from "./components/session";
import { SyncAction, useSyncNow } from "./components/SyncAction";
import { ReadAction } from "./components/ThreadDetail";
import { useMailList } from "./components/useMailList";
import { useWebBase, web } from "./components/web";

const ALL_DAY_FORMAT = new Intl.DateTimeFormat(undefined, {
  dateStyle: "medium",
  timeZone: "UTC",
});

const TIMED_FORMAT = new Intl.DateTimeFormat(undefined, {
  dateStyle: "medium",
  timeStyle: "short",
});

const TIME_ONLY_FORMAT = new Intl.DateTimeFormat(undefined, {
  timeStyle: "short",
});

const KIND_LABELS: Record<string, string> = {
  meeting: "Meeting",
  appointment: "Appointment",
  reservation: "Reservation",
  ticket_or_social: "Event",
};

const STAGE_LABELS: Record<string, string> = {
  proposed: "Proposed",
  invited: "Invited",
  confirmed: "Confirmed",
  updated: "Updated",
  cancelled: "Cancelled",
  reminder: "Reminder",
  rsvp_reply: "RSVP reply",
};

const PARTSTAT_LABELS: Record<string, { value: string; color: Color }> = {
  accepted: { value: "Accepted", color: Color.Green },
  tentative: { value: "Tentative", color: Color.Orange },
  declined: { value: "Declined", color: Color.Red },
  needs_action: { value: "Needs action", color: Color.Yellow },
  delegated: { value: "Delegated", color: Color.SecondaryText },
};

function formatAllDayRange(startDate: Date, endDate: Date | null): string {
  const startLabel = ALL_DAY_FORMAT.format(startDate);
  if (!endDate) return startLabel;
  const inclusiveMs =
    endDate.getTime() > startDate.getTime() ? endDate.getTime() - 86_400_000 : endDate.getTime();
  const endLabel = ALL_DAY_FORMAT.format(new Date(inclusiveMs));
  return endLabel === startLabel ? startLabel : `${startLabel} to ${endLabel}`;
}

function formatTimedRange(startDate: Date, endDate: Date | null): string {
  const startLabel = TIMED_FORMAT.format(startDate);
  if (!endDate) return startLabel;
  const sameDay = startDate.toDateString() === endDate.toDateString();
  const endLabel = sameDay ? TIME_ONLY_FORMAT.format(endDate) : TIMED_FORMAT.format(endDate);
  return `${startLabel} to ${endLabel}`;
}

function parseDateValue(raw: string | null | undefined): Date | null {
  if (!raw) return null;
  const parsed = new Date(raw);
  return Number.isNaN(parsed.getTime()) ? null : parsed;
}

function inviteWhenText(invite: CalendarInvite): string {
  const meta = invite.metadata;
  const startDate = parseDateValue(meta.starts_at_utc ?? meta.starts_at);
  const endDate = parseDateValue(meta.ends_at_utc ?? meta.ends_at);
  if (startDate) {
    return meta.all_day
      ? formatAllDayRange(startDate, endDate)
      : formatTimedRange(startDate, endDate);
  }
  return meta.starts_at ?? "";
}

function eventWhenText(event: CalendarEvent): string {
  if (typeof event.starts_at_utc === "number") {
    const startDate = new Date(event.starts_at_utc * 1000);
    const endDate =
      typeof event.ends_at_utc === "number" ? new Date(event.ends_at_utc * 1000) : null;
    return event.all_day
      ? formatAllDayRange(startDate, endDate)
      : formatTimedRange(startDate, endDate);
  }
  if (event.starts_at_text && event.ends_at_text) {
    return `${event.starts_at_text} to ${event.ends_at_text}`;
  }
  return event.starts_at_text ?? "";
}

function caldavWhenText(event: CalDavEvent): string {
  if (typeof event.starts_at_utc === "number") {
    const startDate = new Date(event.starts_at_utc * 1000);
    const endDate =
      typeof event.ends_at_utc === "number" ? new Date(event.ends_at_utc * 1000) : null;
    return event.all_day
      ? formatAllDayRange(startDate, endDate)
      : formatTimedRange(startDate, endDate);
  }
  if (event.starts_at_text && event.ends_at_text) {
    return `${event.starts_at_text} to ${event.ends_at_text}`;
  }
  return event.starts_at_text ?? "";
}

function isCancelledInvite(invite: CalendarInvite): boolean {
  return (
    (invite.metadata.method ?? "").toUpperCase() === "CANCEL" ||
    (invite.metadata.status ?? "").toUpperCase() === "CANCELLED"
  );
}

function safeIcsFilename(filename: string): string {
  const name = basename(filename.trim());
  if (!name || name === "." || name === "..") return "event.ics";
  return name.endsWith(".ics") ? name : `${name}.ics`;
}

async function saveIcsToDownloads(messageId: string): Promise<void> {
  const toast = await showToast({ style: Toast.Style.Animated, title: "Exporting .ics…" });
  try {
    const { ics, filename } = await getCalendarIcs(messageId);
    const target = join(homedir(), "Downloads", safeIcsFilename(filename));
    await writeFile(target, ics, "utf8");
    toast.style = Toast.Style.Success;
    toast.title = "Saved .ics to Downloads";
    toast.message = basename(target);
    toast.primaryAction = {
      title: "Show in Finder",
      onAction: () => void showInFinder(target),
    };
  } catch (error) {
    toast.style = Toast.Style.Failure;
    toast.title = "Could not export .ics";
    toast.message = error instanceof Error ? error.message : String(error);
  }
}

async function copyIcsToClipboard(messageId: string): Promise<void> {
  const toast = await showToast({ style: Toast.Style.Animated, title: "Copying .ics…" });
  try {
    const { ics } = await getCalendarIcs(messageId);
    await Clipboard.copy(ics);
    toast.style = Toast.Style.Success;
    toast.title = "Copied .ics to clipboard";
  } catch (error) {
    toast.style = Toast.Style.Failure;
    toast.title = "Could not export .ics";
    toast.message = error instanceof Error ? error.message : String(error);
  }
}

function isHttpUrl(value: string | null | undefined): value is string {
  return Boolean(value && (value.startsWith("https://") || value.startsWith("http://")));
}

function CalendarCommand() {
  const [account, setAccount] = useState<string>();
  const { data, error, isLoading, revalidate } = useMailList(getCalendarFeed, [account]);
  const badge = useAccountBadge(account);
  useLiveRefresh(revalidate);
  const webBase = useWebBase();
  const search = useMailSearch(account);
  const sync = useSyncNow(() => {
    revalidate();
    if (search.searching) search.revalidate();
  });

  const detectedByHref = new Map<string, CalendarEvent>();
  const detectedByUid = new Map<string, CalendarEvent>();
  for (const event of data?.events ?? []) {
    if (event.caldav_href) detectedByHref.set(event.caldav_href, event);
    if (event.uid) detectedByUid.set(event.uid, event);
  }
  const caldavEvents = (data?.caldavEvents ?? []).filter((event) => {
    const linked =
      detectedByHref.get(event.href) ??
      (!event.recurrence_id && event.uid ? detectedByUid.get(event.uid) : undefined);
    return search.keep(
      event.title,
      event.location,
      event.organizer,
      event.description,
      linked?.event_kind,
      linked?.stage,
      linked?.confirmation_ref,
    );
  });
  const shownCaldavHrefs = new Set(caldavEvents.map((event) => event.href));
  const shownCaldavUids = new Set(
    caldavEvents
      .filter((event) => !event.recurrence_id)
      .map((event) => event.uid)
      .filter((uid): uid is string => Boolean(uid)),
  );
  const invites = (data?.invites ?? []).filter((invite) =>
    search.keep(
      invite.metadata.summary,
      invite.metadata.location,
      invite.metadata.organizer?.name,
      invite.metadata.organizer?.email,
    ),
  );
  const inviteMessageIds = new Set((data?.invites ?? []).map((invite) => invite.message_id));
  const extraEvents = (data?.events ?? [])
    .filter((event) => !inviteMessageIds.has(event.message_id))
    .filter((event) => !event.caldav_href || !shownCaldavHrefs.has(event.caldav_href))
    .filter((event) => !event.uid || !shownCaldavUids.has(event.uid))
    .filter((event) =>
      search.keep(
        event.title,
        event.event_kind,
        event.stage,
        event.location_or_url,
        event.organizer,
        event.confirmation_ref,
      ),
    );
  const empty =
    !isLoading &&
    !error &&
    caldavEvents.length === 0 &&
    invites.length === 0 &&
    extraEvents.length === 0 &&
    !data?.caldavError &&
    !data?.invitesError &&
    !data?.eventsError;
  const caldavTitle = data?.caldavHost ? `Calendar (${data.caldavHost})` : "Connected Calendar";

  return (
    <List
      isLoading={isLoading || search.isLoading || sync.syncing}
      searchBarPlaceholder="Filter calendar events, invites, or search all mail"
      searchBarAccessory={<AccountDropdown onChange={setAccount} />}
      actions={
        <ActionPanel>
          <SyncAction sync={sync} />
        </ActionPanel>
      }
      {...search.listProps}
    >
      {error && !data && <MailLoadError error={error} retry={revalidate} />}
      {empty && !search.searching && (
        <List.EmptyView
          icon={Icon.Calendar}
          title="No calendar events or invites"
          description="Connected CalDAV events, invites, and dated bookings in synced mail show up here."
          actions={
            <ActionPanel>
              <SyncAction sync={sync} />
            </ActionPanel>
          }
        />
      )}
      {data?.caldavError && (
        <List.Section title={caldavTitle}>
          <List.Item
            icon={{ source: Icon.ExclamationMark, tintColor: Color.Red }}
            title="Connected calendar unavailable"
            subtitle={data.caldavError}
            actions={
              <ActionPanel>
                <Action title="Retry" icon={Icon.ArrowClockwise} onAction={revalidate} />
              </ActionPanel>
            }
          />
        </List.Section>
      )}
      {caldavEvents.length > 0 && (
        <List.Section title={caldavTitle} subtitle={`${caldavEvents.length}`}>
          {caldavEvents.map((event) => {
            const linked =
              detectedByHref.get(event.href) ??
              (!event.recurrence_id && event.uid ? detectedByUid.get(event.uid) : undefined);
            const cancelled = (event.status ?? "").toUpperCase() === "CANCELLED";
            const when = caldavWhenText(event);
            const subtitle = [
              when,
              event.location,
              event.organizer,
              linked?.confirmation_ref ? `Ref ${linked.confirmation_ref}` : null,
            ]
              .filter(Boolean)
              .join(" · ");
            return (
              <List.Item
                key={`${event.href}:${event.uid}:${event.recurrence_id ?? ""}`}
                icon={
                  cancelled
                    ? { source: Icon.XMarkCircle, tintColor: Color.Red }
                    : { source: Icon.Calendar, tintColor: Color.Purple }
                }
                title={event.title || "(no title)"}
                subtitle={subtitle || undefined}
                accessories={[
                  cancelled
                    ? { tag: { value: "Cancelled", color: Color.Red } }
                    : { tag: { value: "CalDAV", color: Color.Purple } },
                ]}
                actions={
                  <ActionPanel>
                    {linked?.thread_id && (
                      <ReadAction
                        title="Read Source Email"
                        threadId={linked.thread_id}
                        webPath={web.invites()}
                        onChange={revalidate}
                      />
                    )}
                    {linked && typeof linked.starts_at_utc === "number" && (
                      <Action
                        title="Save .ics to Downloads"
                        icon={Icon.Download}
                        onAction={() => void saveIcsToDownloads(linked.message_id)}
                      />
                    )}
                    {linked && typeof linked.starts_at_utc === "number" && (
                      <Action
                        title="Copy .ics"
                        icon={Icon.Clipboard}
                        onAction={() => void copyIcsToClipboard(linked.message_id)}
                      />
                    )}
                    {isHttpUrl(event.location) && (
                      <Action.OpenInBrowser title="Open Event Link" url={event.location} />
                    )}
                    {linked?.confirmation_ref && (
                      <Action.CopyToClipboard
                        title="Copy Reference"
                        icon={Icon.Clipboard}
                        content={linked.confirmation_ref}
                      />
                    )}
                    {webBase && (
                      <Action.OpenInBrowser
                        title="Open Calendar in mxr"
                        url={`${webBase}${web.invites()}`}
                      />
                    )}
                    <Action.CopyToClipboard
                      title="Copy Event Details"
                      icon={Icon.Clipboard}
                      content={[event.title, when, event.location, event.organizer]
                        .filter(Boolean)
                        .join("\n")}
                    />
                    <ActionPanel.Section>
                      <SyncAction sync={sync} />
                    </ActionPanel.Section>
                  </ActionPanel>
                }
              />
            );
          })}
        </List.Section>
      )}
      {data?.invitesError && (
        <List.Section title="Calendar Invites">
          <List.Item
            icon={{ source: Icon.ExclamationMark, tintColor: Color.Red }}
            title="Calendar invites unavailable"
            subtitle={data.invitesError}
            actions={
              <ActionPanel>
                <Action title="Retry" icon={Icon.ArrowClockwise} onAction={revalidate} />
              </ActionPanel>
            }
          />
        </List.Section>
      )}
      {invites.length > 0 && (
        <List.Section title="Calendar Invites" subtitle={`${invites.length}`}>
          {invites.map((invite) => {
            const cancelled = isCancelledInvite(invite);
            const when = inviteWhenText(invite);
            const organizer =
              invite.metadata.organizer?.name || invite.metadata.organizer?.email || undefined;
            const partstat = invite.metadata.viewer_partstat
              ? PARTSTAT_LABELS[invite.metadata.viewer_partstat]
              : undefined;
            return (
              <List.Item
                key={invite.id}
                icon={
                  cancelled
                    ? { source: Icon.XMarkCircle, tintColor: Color.Red }
                    : { source: Icon.Calendar, tintColor: Color.Blue }
                }
                title={invite.metadata.summary || "(no title)"}
                subtitle={[when, invite.metadata.location, organizer].filter(Boolean).join(" · ")}
                accessories={[
                  ...badge(invite.account_id),
                  cancelled
                    ? { tag: { value: "Cancelled", color: Color.Red } }
                    : partstat
                      ? { tag: partstat }
                      : invite.metadata.is_update
                        ? { tag: { value: "Updated", color: Color.Orange } }
                        : {},
                ].filter((accessory) => Object.keys(accessory).length > 0)}
                actions={
                  <ActionPanel>
                    <Action
                      title="Save .ics to Downloads"
                      icon={Icon.Download}
                      onAction={() => void saveIcsToDownloads(invite.message_id)}
                    />
                    <Action
                      title="Copy .ics"
                      icon={Icon.Clipboard}
                      onAction={() => void copyIcsToClipboard(invite.message_id)}
                    />
                    {webBase && (
                      <Action.OpenInBrowser
                        title="Open Calendar in mxr"
                        url={`${webBase}${web.invites()}`}
                      />
                    )}
                    <ActionPanel.Section>
                      <SyncAction sync={sync} />
                    </ActionPanel.Section>
                  </ActionPanel>
                }
              />
            );
          })}
        </List.Section>
      )}
      {data?.eventsError && (
        <List.Section title="Detected Events">
          <List.Item
            icon={{ source: Icon.ExclamationMark, tintColor: Color.Red }}
            title="Detected events unavailable"
            subtitle={data.eventsError}
            actions={
              <ActionPanel>
                <Action title="Retry" icon={Icon.ArrowClockwise} onAction={revalidate} />
              </ActionPanel>
            }
          />
        </List.Section>
      )}
      {extraEvents.length > 0 && (
        <List.Section title="Detected Events" subtitle={`${extraEvents.length}`}>
          {extraEvents.map((event) => {
            const cancelled = event.stage === "cancelled";
            const kindLabel = KIND_LABELS[event.event_kind] ?? event.event_kind;
            const stageLabel = STAGE_LABELS[event.stage] ?? event.stage;
            const when = eventWhenText(event);
            const subtitle = [
              when,
              event.location_or_url,
              event.organizer,
              event.confirmation_ref ? `Ref ${event.confirmation_ref}` : null,
            ]
              .filter(Boolean)
              .join(" · ");
            return (
              <List.Item
                key={event.id}
                icon={
                  cancelled
                    ? { source: Icon.XMarkCircle, tintColor: Color.Red }
                    : { source: Icon.Calendar, tintColor: Color.Green }
                }
                title={event.title || "(no title)"}
                subtitle={subtitle || undefined}
                accessories={[
                  ...badge(event.account_id),
                  { tag: kindLabel },
                  {
                    tag: {
                      value: stageLabel,
                      color: cancelled
                        ? Color.Red
                        : event.stage === "updated"
                          ? Color.Orange
                          : Color.SecondaryText,
                    },
                  },
                ]}
                actions={
                  <ActionPanel>
                    {event.thread_id && (
                      <ReadAction
                        title="Read Source Email"
                        threadId={event.thread_id}
                        webPath={web.invites()}
                        onChange={revalidate}
                      />
                    )}
                    {typeof event.starts_at_utc === "number" && (
                      <Action
                        title="Save .ics to Downloads"
                        icon={Icon.Download}
                        onAction={() => void saveIcsToDownloads(event.message_id)}
                      />
                    )}
                    {typeof event.starts_at_utc === "number" && (
                      <Action
                        title="Copy .ics"
                        icon={Icon.Clipboard}
                        onAction={() => void copyIcsToClipboard(event.message_id)}
                      />
                    )}
                    {isHttpUrl(event.location_or_url) && (
                      <Action.OpenInBrowser title="Open Event Link" url={event.location_or_url} />
                    )}
                    {event.confirmation_ref && (
                      <Action.CopyToClipboard
                        title="Copy Reference"
                        icon={Icon.Clipboard}
                        content={event.confirmation_ref}
                      />
                    )}
                    {webBase && (
                      <Action.OpenInBrowser
                        title="Open Calendar in mxr"
                        url={`${webBase}${web.invites()}`}
                      />
                    )}
                    <ActionPanel.Section>
                      <SyncAction sync={sync} />
                    </ActionPanel.Section>
                  </ActionPanel>
                }
              />
            );
          })}
        </List.Section>
      )}
      <SearchSection search={search} badge={badge} sync={sync} onChange={revalidate} />
    </List>
  );
}

export default withCommandSession(CalendarCommand);
