import { mxr } from "@/api/client";
import type { CalendarMetadataView } from "@/features/mailbox/types";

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
