import { useQuery } from "@tanstack/react-query";

import { mxr } from "@/api/client";
import type { components } from "@/api/generated";
import { browserTimeZone } from "@/features/time/api";
import { useUiPrefs } from "@/state/uiPrefsStore";

type Schemas = components["schemas"];
export type Todo = Schemas["TodoData"];
export type TodoRunway = Schemas["TodoRunwayData"];
export type TodoCatchup = Schemas["TodoCatchupData"];
export type TodoChange = Schemas["TodoChangeData"];
export type TodoField = Schemas["TodoFieldData"];
export type TodoPaymentDetails = Schemas["TodoPaymentDetailsData"];
export type TodoPaymentField = Schemas["TodoPaymentFieldData"];
type TodoStateAction = Schemas["TodoStateActionData"];
type TodoResolutionAction = Schemas["TodoResolutionActionData"];
type TodoCatchupDecision = Schemas["TodoCatchupDecisionData"];

export const TODO_KEY = ["todos"] as const;

export type MicrosoftTodoLink = Schemas["MicrosoftTodoSendData"];

export function useMicrosoftTodoStatus() {
  return useQuery({
    queryKey: ["microsoft-todo", "status"],
    queryFn: async () => {
      const answer = await mxr().get("/api/v1/mail/todos/microsoft");
      return answer.status;
    },
    staleTime: 60_000,
    retry: false,
  });
}

export async function linkMicrosoftTodo(
  id: string,
  fingerprint: string | undefined,
  accountId: string,
): Promise<MicrosoftTodoLink> {
  const answer = await mxr().post("/api/v1/mail/todos/{todo_id}/microsoft", {
    params: { path: { todo_id: id } },
    body: {
      account_id: accountId,
      dry_run: fingerprint === undefined,
      fingerprint,
    },
  });
  return answer.result;
}

export async function syncMicrosoftTodo(id: string, dryRun: boolean, accountId: string) {
  const answer = await mxr().post("/api/v1/mail/todos/microsoft/sync", {
    body: { todo_id: id, account_id: accountId, dry_run: dryRun },
  });
  return answer.sync;
}

export async function fetchRunway(account: string | null, markSeen: boolean): Promise<TodoRunway> {
  const answer = await mxr().get("/api/v1/mail/todos", {
    params: {
      query: {
        account: account || undefined,
        mark_seen: markSeen || undefined,
      },
    },
  });
  return answer.runway;
}

async function fetchCatchup(account: string | null): Promise<TodoCatchup> {
  return (
    await mxr().get("/api/v1/mail/todos/catchup", {
      params: { query: { account: account || undefined } },
    })
  ).catchup;
}

async function fetchExpired(account: string | null): Promise<Todo[]> {
  const answer = await mxr().get("/api/v1/mail/todos/in/{state}", {
    params: {
      path: { state: "expired" },
      query: { account: account || undefined },
    },
  });
  return answer.todos;
}

export async function fetchPaymentDetails(id: string): Promise<TodoPaymentDetails> {
  const answer = await mxr().get("/api/v1/mail/todos/{todo_id}/payment-details", {
    params: { path: { todo_id: id } },
  });
  return answer.details;
}

export function useCatchupQuery(enabled = true) {
  const account = useUiPrefs((s) => s.accountScope);
  return useQuery({
    queryKey: [...TODO_KEY, "catchup", account ?? "all"],
    queryFn: () => fetchCatchup(account),
    enabled,
  });
}

export function useExpiredQuery(enabled = true) {
  const account = useUiPrefs((s) => s.accountScope);
  return useQuery({
    queryKey: [...TODO_KEY, "expired", account ?? "all"],
    queryFn: () => fetchExpired(account),
    enabled,
  });
}

export async function setTodoState(
  ids: string[],
  action: TodoStateAction,
  dryRun = false,
  expiresAt?: number,
): Promise<TodoChange> {
  const answer = await mxr().post("/api/v1/mail/todos/state", {
    sendBefore: expiresAt,
    body: { todo_ids: ids, action, dry_run: dryRun },
  });
  return answer.change;
}

export async function resolveTodoSuggestion(
  todoId: string,
  suggestionId: string,
  action: TodoResolutionAction,
  dryRun = false,
  expiresAt?: number,
): Promise<TodoChange> {
  const answer = await mxr().post("/api/v1/mail/todos/{todo_id}/resolution", {
    params: { path: { todo_id: todoId } },
    sendBefore: expiresAt,
    body: { suggestion_id: suggestionId, action, dry_run: dryRun },
  });
  return answer.change;
}

export async function scheduleTodo(
  id: string,
  when: string | null,
  expiresAt?: number,
): Promise<TodoChange> {
  const answer = await mxr().post("/api/v1/mail/todos/{todo_id}/schedule", {
    params: { path: { todo_id: id } },
    sendBefore: expiresAt,
    body: { when, time_zone: browserTimeZone() },
  });
  return answer.change;
}

export async function editTodo(
  id: string,
  edits: { field: string; value: string }[],
): Promise<TodoChange> {
  const answer = await mxr().post("/api/v1/mail/todos/{todo_id}/edit", {
    params: { path: { todo_id: id } },
    body: { edits, time_zone: browserTimeZone() },
  });
  return answer.change;
}

export async function createTodo(input: {
  messageId: string;
  title: string;
  due?: string;
}): Promise<TodoChange> {
  const answer = await mxr().post("/api/v1/mail/todos", {
    body: {
      message_id: input.messageId,
      title: input.title,
      due: input.due || undefined,
      time_zone: browserTimeZone(),
    },
  });
  return answer.change;
}

export async function setCatchup(
  account: string | null,
  decision: TodoCatchupDecision,
  dryRun = false,
  expiresAt?: number,
): Promise<TodoChange> {
  const answer = await mxr().post("/api/v1/mail/todos/catchup", {
    sendBefore: expiresAt,
    body: { account_id: account ?? undefined, decision, dry_run: dryRun },
  });
  return answer.change;
}

export async function correctTodo(
  todoId: string,
  reason: "not_a_todo" | "not_mine" | "already_done" | "wrong_details",
  edits: { field: string; value: string }[] = [],
  dryRun = false,
): Promise<TodoChange> {
  const answer = await mxr().post("/api/v1/mail/todos/{todo_id}/correct", {
    params: { path: { todo_id: todoId } },
    body: { reason, edits, time_zone: browserTimeZone(), dry_run: dryRun },
  });
  return answer.change;
}
export async function undoTodoCorrection(
  todoId: string,
  correctionId: string,
  expiresAt?: number,
): Promise<TodoChange> {
  const answer = await mxr().post("/api/v1/mail/todos/{todo_id}/correction/undo", {
    params: { path: { todo_id: todoId } },
    sendBefore: expiresAt,
    body: { correction_id: correctionId, dry_run: false },
  });
  return answer.change;
}
