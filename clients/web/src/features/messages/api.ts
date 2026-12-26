import { queryOptions, useQuery } from "@tanstack/react-query";

import { mxr } from "@/api/client";
import type { components } from "@/api/generated";
import { getActiveQueryClient } from "@/lib/queryClient";
import { useUiPrefs } from "@/state/uiPrefsStore";

import { NO_FILTER, type MessagesFilter } from "./filters";

type Schemas = components["schemas"];
export type MessagesData = Schemas["MessagesData"];
export type MessagesRow = Schemas["MessagesRowData"];
export type MessagesRowDraft = Schemas["MessagesRowDraftData"];
export type MessagesTopic = Schemas["MessagesTopicData"];
export type PersonPage = Schemas["PersonPageData"];
export type Conversation = Schemas["ConversationData"];
export type ConversationMessage = Schemas["ConversationMessageData"];
export type AckPlan = Schemas["AckPlanData"];
export type PersonMerge = Schemas["PersonMergeData"];
export type MergeSuggestion = Schemas["MergeSuggestionData"];
export type MessagesTurn = Schemas["MessagesTurnData"];

export const MESSAGES_KEY = ["messages-mode"] as const;

export const LOADING_MESSAGES: MessagesData = {
  generated_at: "",
  header: "",
  your_turn: [],
  pinned: [],
  recent: [],
  quiet: [],
  recent_total: 0,
  quiet_total: 0,
  row_count: 0,
  thread_count: 0,
  merge_suggestion_count: 0,
};

export async function fetchMessages(
  account: string | null,
  filter: MessagesFilter,
  signal?: AbortSignal,
): Promise<MessagesData> {
  const answer = await mxr().get("/api/v1/mail/people", {
    params: {
      query: {
        account: account || undefined,
        turn: filter.turn || undefined,
        unread: filter.unread || undefined,
        pace: filter.pastPace || undefined,
      },
    },
    signal,
  });
  return answer.messages;
}

const LIST_ACCOUNT_AT = MESSAGES_KEY.length + 1;

export function messagesQuery(account: string | null, filter: MessagesFilter = NO_FILTER) {
  return queryOptions({
    queryKey: [
      ...MESSAGES_KEY,
      "list",
      account ?? "all",
      filter.turn ?? "attention",
      ...(filter.unread ? ["unread"] : []),
      ...(filter.pastPace ? ["pace"] : []),
    ],
    queryFn: ({ signal }) => fetchMessages(account, filter, signal),
    staleTime: 15_000,
  });
}

export function useMessagesQuery(filter: MessagesFilter = NO_FILTER) {
  const account = useUiPrefs((s) => s.accountScope);
  const scope = account ?? "all";
  return useQuery({
    ...messagesQuery(account, filter),
    placeholderData: (previous, previousQuery) => {
      if (previousQuery?.queryKey[LIST_ACCOUNT_AT] !== scope) return undefined;
      return previousQuery.queryKey[LIST_ACCOUNT_AT + 1] === (filter.turn ?? "attention")
        ? previous
        : LOADING_MESSAGES;
    },
    refetchInterval: 60_000,
  });
}

export async function fetchPerson(
  account: string | null,
  person: string,
  topic: string | null,
  signal?: AbortSignal,
): Promise<PersonPage> {
  const answer = await mxr().get("/api/v1/mail/people/page", {
    params: {
      query: {
        account: account || undefined,
        person,
        topic: topic || undefined,
      },
    },
    signal,
  });
  return answer.page;
}

const personKey = (account: string | null, person: string | null, topic: string | null) =>
  [...MESSAGES_KEY, "person", account ?? "all", person, topic] as const;

export function rememberTopicPage(person: string, topic: string): void {
  const account = useUiPrefs.getState().accountScope;
  const client = getActiveQueryClient();
  const page = client?.getQueryState<PersonPage>(personKey(account, person, null));
  const topicKey = personKey(account, person, topic);
  if (!client || !page?.data || page.isInvalidated) return;
  if ((client.getQueryState(topicKey)?.dataUpdatedAt ?? 0) >= page.dataUpdatedAt) return;
  client.setQueryData(topicKey, page.data, { updatedAt: page.dataUpdatedAt });
}

export function usePersonQuery(person: string | null, topic: string | null) {
  const account = useUiPrefs((s) => s.accountScope);
  return useQuery({
    queryKey: personKey(account, person, topic),
    queryFn: ({ signal }) => fetchPerson(account, person ?? "", topic, signal),
    enabled: person !== null,
    staleTime: 15_000,
    placeholderData: (previous, previousQuery) =>
      previousQuery?.queryKey[3] === person ? previous : undefined,
  });
}

export async function previewAck(threadId: string, signal?: AbortSignal): Promise<AckPlan> {
  const answer = await mxr().post("/api/v1/mail/people/ack", {
    body: { thread_id: threadId, dry_run: true },
    signal,
  });
  return answer.ack;
}

export async function sendAck(plan: AckPlan): Promise<AckPlan> {
  const answer = await mxr().post("/api/v1/mail/people/ack", {
    body: {
      thread_id: plan.thread_id,
      dry_run: false,
      expect_text: plan.text,
      preview_token: plan.preview_token,
    },
  });
  return answer.ack;
}

export async function mergePeople(
  accountId: string,
  into: string,
  addresses: string[],
  dryRun: boolean,
): Promise<PersonMerge> {
  const answer = await mxr().post("/api/v1/mail/people/merge", {
    body: { account_id: accountId, into, addresses, dry_run: dryRun },
  });
  return answer.merge;
}

export async function setPinned(accountId: string, email: string, pinned: boolean): Promise<void> {
  const path = pinned ? "/api/v1/platform/cadence/watch" : "/api/v1/platform/cadence/unwatch";
  await mxr().post(path, { body: { account_id: accountId, email } });
}

export async function refreshAnswered(threadId: string): Promise<void> {
  await refreshMessages();
  await getActiveQueryClient()?.refetchQueries({
    queryKey: [...MESSAGES_KEY, "person"],
    type: "inactive",
    predicate: ({ state }) =>
      // SAFETY: only person pages are stored under this key.
      (state.data as PersonPage | undefined)?.conversation?.thread_id === threadId,
  });
}

export async function refreshMessages(): Promise<void> {
  await getActiveQueryClient()
    ?.invalidateQueries({ queryKey: MESSAGES_KEY })
    .catch(() => undefined);
}
