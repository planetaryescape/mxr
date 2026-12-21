import { useQuery } from "@tanstack/react-query";

import { apiFetch } from "@/api/client";
import type { components } from "@/api/generated";
import { useUiPrefs } from "@/state/uiPrefsStore";

type Schemas = components["schemas"];

export interface NowBreakthrough {
  account_id: string;
  message_id: string;
  thread_id: string;
  sender_email: string;
  sender_name?: string | null;
  subject: string;
  date: string;
  home: string;
  level: string;
  why: string;
  source: string;
  model?: string | null;
  unread?: boolean;
}

export interface UnaccountedInbox {
  unread_count: number;
  inbox_unread_total: number;
  sample_senders?: string[];
  sample_subjects?: string[];
}

export type Now = Schemas["NowData"] & {
  breakthroughs?: NowBreakthrough[];
  breakthrough_total?: number;
  unaccounted?: UnaccountedInbox | null;
};
export type NowPerson = Schemas["NowPersonData"];
export type NowTodo = Schemas["NowTodoData"];
export type NowUpdatesCard = Schemas["NowUpdatesCardData"];
export type NowReadingPick = Schemas["NowReadingPickData"];
type NowResponse = Extract<Schemas["ResponseData"], { kind: "Now" }>;

export const NOW_KEY = ["now"] as const;

export async function fetchNow(account: string | null): Promise<Now> {
  const query = account ? `?account=${encodeURIComponent(account)}` : "";
  const answer = await apiFetch<NowResponse>(`/api/v1/mail/now${query}`);
  return answer.now;
}

export async function dismissBreakthrough(messageId: string, threadId: string): Promise<void> {
  await apiFetch("/api/v1/mail/now/breakthroughs/dismiss", {
    method: "POST",
    body: JSON.stringify({ message_ids: [messageId], thread_ids: [threadId] }),
  });
}

export function useNowQuery() {
  const account = useUiPrefs((s) => s.accountScope);
  return useQuery({
    queryKey: [...NOW_KEY, account ?? "all"],
    queryFn: () => fetchNow(account),
    staleTime: 15_000,
    refetchInterval: 60_000,
  });
}
