import { apiFetch } from "@/api/client";

export interface ScreenerEntry {
  sender_email: string;
  display_name?: string | null;
  message_count: number;
  latest_subject: string;
  latest_at: string;
}

export type ScreenerDisposition = "allow" | "deny" | "feed" | "paper_trail" | "unknown";

export function fetchScreenerQueue(accountId: string, allSenders = false) {
  const all = allSenders ? "&all_senders=true" : "";
  return apiFetch<{ entries: ScreenerEntry[] }>(
    `/api/v1/mail/screener/queue?account_id=${accountId}&limit=500${all}`,
  );
}

export function setScreenerDecision(input: {
  accountId: string;
  senderEmail: string;
  disposition: ScreenerDisposition;
}) {
  return apiFetch<unknown>("/api/v1/mail/screener/decisions", {
    method: "POST",
    body: {
      account_id: input.accountId,
      sender_email: input.senderEmail,
      disposition: input.disposition,
    },
  });
}

export interface ScreenerDecision {
  account_id: string;
  sender_email: string;
  disposition: ScreenerDisposition;
  route_label?: string | null;
  decided_at: string;
}

export function fetchScreenerDecisions(accountId: string) {
  return apiFetch<{ decisions: ScreenerDecision[] }>(
    `/api/v1/mail/screener/decisions?account_id=${encodeURIComponent(accountId)}`,
  );
}

export function clearScreenerDecision(input: {
  accountId: string;
  senderEmail: string;
  expiresAt?: number;
}) {
  return apiFetch<unknown>("/api/v1/mail/screener/decisions", {
    method: "DELETE",
    expiresAt: input.expiresAt,
    body: {
      account_id: input.accountId,
      sender_email: input.senderEmail,
    },
  });
}
