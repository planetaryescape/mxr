import {
  deleteCalendarEventFromCalDav,
  exportCalendarIcs,
  getCalDavStatus,
  listCalDavEvents,
  listCalendarEvents,
  pushCalendarEventToCalDav,
  type CalDavEventsData,
  type CalDavWriteOptions,
  type ListCalDavEventsInput,
  type Schemas,
} from "mxr-sdk";

import { mxr } from "@/api/client";
import type { CalendarMetadataView } from "@/features/mailbox/types";

export type CalendarEventData = Schemas["CalendarEventData"];
export type CalDavEventData = Schemas["CalDavEventData"];
export type CalDavStatusData = Schemas["CalDavStatusData"];
export type CalDavWriteData = Schemas["CalDavWriteData"];
export type { CalDavEventsData };

export interface CalendarInviteData {
  id: string;
  account_id: string;
  message_id: string;
  thread_id?: string | null;
  metadata: CalendarMetadataView;
  created_at: number;
  updated_at: number;
}

export function fetchInvites(account?: string) {
  return mxr().get("/api/v1/mail/invites", {
    params: { query: { limit: 200, account: account || undefined } },
  });
}

export function fetchCalendarEvents(account?: string) {
  return listCalendarEvents(mxr(), { limit: 200, account });
}

export function fetchCalDavStatus() {
  return getCalDavStatus(mxr());
}

export function fetchCalDavEvents(input: ListCalDavEventsInput = {}) {
  return listCalDavEvents(mxr(), input);
}

export function pushCalendarEventCalDav(messageId: string, options: CalDavWriteOptions = {}) {
  return pushCalendarEventToCalDav(mxr(), messageId, options);
}

export function deleteCalendarEventCalDav(messageId: string, options: CalDavWriteOptions = {}) {
  return deleteCalendarEventFromCalDav(mxr(), messageId, options);
}

export async function downloadCalendarIcs(messageId: string): Promise<void> {
  const { ics, filename } = await exportCalendarIcs(mxr(), messageId);
  const blob = new Blob([ics], { type: "text/calendar;charset=utf-8" });
  const url = URL.createObjectURL(blob);
  try {
    const link = document.createElement("a");
    link.href = url;
    link.download = filename || "event.ics";
    document.body.appendChild(link);
    link.click();
    link.remove();
  } finally {
    URL.revokeObjectURL(url);
  }
}
