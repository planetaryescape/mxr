import { mxr } from "@/api/client";

export interface ScreenerEntry {
  sender_email: string;
  display_name?: string | null;
  message_count: number;
  latest_subject: string;
  latest_at: string;
}

export type ScreenerDisposition = "allow" | "deny" | "feed" | "paper_trail" | "unknown";

export function fetchScreenerQueue(accountId: string, allSenders = false) {
  return mxr().get("/api/v1/mail/screener/queue", {
    params: {
      query: {
        account_id: accountId,
        limit: 500,
        all_senders: allSenders || undefined,
      },
    },
  });
}

export function setScreenerDecision(input: {
  accountId: string;
  senderEmail: string;
  disposition: ScreenerDisposition;
}) {
  return mxr().post("/api/v1/mail/screener/decisions", {
    body: {
      account_id: input.accountId,
      sender_email: input.senderEmail,
      disposition: input.disposition,
    },
  });
}

export function fetchScreenerDecisions(accountId: string) {
  return mxr().get("/api/v1/mail/screener/decisions", {
    params: { query: { account_id: accountId } },
  });
}

export function clearScreenerDecision(input: {
  accountId: string;
  senderEmail: string;
  expiresAt?: number;
}) {
  return mxr().del("/api/v1/mail/screener/decisions", {
    sendBefore: input.expiresAt,
    body: {
      account_id: input.accountId,
      sender_email: input.senderEmail,
    },
  });
}
