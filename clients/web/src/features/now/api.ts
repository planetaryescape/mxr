import { queryOptions, useQuery } from "@tanstack/react-query";

import { mxr } from "@/api/client";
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

export const NOW_KEY = ["now"] as const;

export async function fetchNow(account: string | null): Promise<Now> {
  return (
    await mxr().get("/api/v1/mail/now", {
      params: { query: { account: account || undefined } },
    })
  ).now;
}

export async function dismissBreakthrough(messageId: string, threadId: string): Promise<void> {
  await mxr().post("/api/v1/mail/now/breakthroughs/dismiss", {
    body: { message_ids: [messageId], thread_ids: [threadId] },
  });
}

export function nowQuery(account: string | null) {
  return queryOptions({
    queryKey: [...NOW_KEY, account ?? "all"],
    queryFn: () => fetchNow(account),
    staleTime: 15_000,
  });
}

export function useNowQuery() {
  const account = useUiPrefs((s) => s.accountScope);
  return useQuery({ ...nowQuery(account), refetchInterval: 60_000 });
}
