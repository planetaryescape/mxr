import { exportCalendarIcs, listCalDavEvents, listCalendarEvents } from "mxr-sdk";
import { bridge } from "./client";
import type {
  CalDavEvent,
  CalendarEvent,
  CalendarInvite,
  MessagesData,
  ModeKind,
  NowData,
  ReadingEdition,
  RecordLedger,
  Reply,
  Schemas,
  TodoRunway,
  UpdatesDigest,
} from "./types";

export async function getNow(account?: string, signal?: AbortSignal): Promise<NowData> {
  const { now } = await bridge(
    (mxr) => mxr.get("/api/v1/mail/now", { params: { query: { account } }, signal }),
    signal,
  );
  return now;
}

export interface MessagesFilter {
  turn?: "all" | "mine" | "theirs";
  unread?: boolean;
  pace?: boolean;
}

export async function getMessages(
  account?: string,
  filter: MessagesFilter = {},
): Promise<MessagesData> {
  const { messages } = await bridge((mxr) =>
    mxr.get("/api/v1/mail/people", {
      params: {
        query: {
          limit: 200,
          turn: filter.turn,
          unread: filter.unread || undefined,
          pace: filter.pace || undefined,
          account,
        },
      },
    }),
  );
  return messages;
}

export async function getTodo(account?: string): Promise<TodoRunway> {
  const { runway } = await bridge((mxr) =>
    mxr.get("/api/v1/mail/todos", { params: { query: { account } } }),
  );
  return runway;
}

export async function getUpdates(account?: string): Promise<UpdatesDigest> {
  const { digest } = await bridge((mxr) =>
    mxr.get("/api/v1/mail/updates", { params: { query: { account } } }),
  );
  return digest;
}

export async function getReading(account?: string): Promise<ReadingEdition> {
  const { edition } = await bridge((mxr) =>
    mxr.get("/api/v1/mail/reading", { params: { query: { account } } }),
  );
  return edition;
}

export async function getRecords(account?: string): Promise<RecordLedger> {
  const { ledger } = await bridge((mxr) =>
    mxr.get("/api/v1/mail/records", { params: { query: { limit: 100, account } } }),
  );
  return ledger;
}

export interface CalendarFeed {
  invites: CalendarInvite[];
  events: CalendarEvent[];
  caldavEvents: CalDavEvent[];
  caldavConnected: boolean;
  caldavHost?: string | null;
  invitesError?: string;
  eventsError?: string;
  caldavError?: string;
}

export async function getCalendarFeed(account?: string): Promise<CalendarFeed> {
  const [invitesResult, eventsResult, caldavResult] = await Promise.allSettled([
    bridge((mxr) =>
      mxr.get("/api/v1/mail/invites", { params: { query: { limit: 200, account } } }),
    ),
    bridge((mxr) => listCalendarEvents(mxr, { limit: 200, account })),
    bridge((mxr) => listCalDavEvents(mxr, { limit: 200 })),
  ]);
  if (
    invitesResult.status === "rejected" &&
    eventsResult.status === "rejected" &&
    caldavResult.status === "rejected"
  ) {
    throw invitesResult.reason;
  }
  return {
    invites: invitesResult.status === "fulfilled" ? invitesResult.value.invites : [],
    events: eventsResult.status === "fulfilled" ? eventsResult.value : [],
    caldavEvents: caldavResult.status === "fulfilled" ? caldavResult.value.events : [],
    caldavConnected: caldavResult.status === "fulfilled" ? caldavResult.value.connected : false,
    caldavHost: caldavResult.status === "fulfilled" ? caldavResult.value.host : null,
    invitesError:
      invitesResult.status === "rejected"
        ? invitesResult.reason instanceof Error
          ? invitesResult.reason.message
          : String(invitesResult.reason)
        : undefined,
    eventsError:
      eventsResult.status === "rejected"
        ? eventsResult.reason instanceof Error
          ? eventsResult.reason.message
          : String(eventsResult.reason)
        : undefined,
    caldavError:
      caldavResult.status === "rejected"
        ? caldavResult.reason instanceof Error
          ? caldavResult.reason.message
          : String(caldavResult.reason)
        : undefined,
  };
}

export function getCalendarIcs(messageId: string): Promise<{ ics: string; filename: string }> {
  return bridge((mxr) => exportCalendarIcs(mxr, messageId));
}

export type DoneMode = Exclude<ModeKind, "archive">;

export function markDone(
  mode: DoneMode,
  threadIds: string[],
  dryRun: boolean,
  todoIds?: string[],
): Promise<Reply<"ModeDone">> {
  return bridge((mxr) =>
    mxr.post("/api/v1/mail/modes/{mode}/done", {
      params: { path: { mode } },
      body: { thread_ids: threadIds, todo_ids: todoIds, dry_run: dryRun },
    }),
  );
}

export function tickOffTodo(todoId: string, dryRun: boolean): Promise<Reply<"TodoChange">> {
  return bridge((mxr) =>
    mxr.post("/api/v1/mail/todos/state", {
      body: { todo_ids: [todoId], action: "done", dry_run: dryRun },
    }),
  );
}

export function resolveTodoCompletion(
  todoId: string,
  suggestionId: string,
  action: "accept" | "undo",
  dryRun: boolean,
): Promise<Reply<"TodoChange">> {
  const body: Schemas["TodoResolutionBody"] = {
    action,
    suggestion_id: suggestionId,
    dry_run: dryRun,
  };
  return bridge((mxr) =>
    mxr.post("/api/v1/mail/todos/{todo_id}/resolution", {
      params: { path: { todo_id: todoId } },
      body,
    }),
  );
}

export function letGoDigest(
  digest: UpdatesDigest,
  dryRun: boolean,
): Promise<Reply<"UpdatesLetGo">> {
  return bridge((mxr) =>
    mxr.post("/api/v1/mail/updates/let-go", {
      body: { cut: digest.cut.at, selection_token: digest.selection_token, dry_run: dryRun },
    }),
  );
}

export function saveForLater(itemKey: string, dryRun: boolean): Promise<Reply<"ReadingLater">> {
  return bridge((mxr) =>
    mxr.post("/api/v1/mail/reading/later", {
      body: { item_keys: [itemKey], later: true, dry_run: dryRun },
    }),
  );
}

export function undoMutation(mutationId: string): Promise<unknown> {
  return bridge((mxr) =>
    mxr.post("/api/v1/mail/mutations/undo", { body: { mutation_id: mutationId } }),
  );
}

export function dismissBreakthrough(messageId: string, threadId: string): Promise<unknown> {
  return bridge((mxr) =>
    mxr.post("/api/v1/mail/now/breakthroughs/dismiss", {
      body: { message_ids: [messageId], thread_ids: [threadId] },
    }),
  );
}
