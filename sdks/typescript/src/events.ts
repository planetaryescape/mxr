import type { components } from "./generated.js";

type WireDaemonEvent = components["schemas"]["DaemonEvent"];

type Prettify<T> = { [K in keyof T]: T[K] } & {};

type NormalizeDaemonEvent<E> = E extends { event: infer K extends string }
  ? Prettify<Omit<E, "event"> & { type: K; event?: K }>
  : never;

/** Known daemon event variants normalized with a discriminant `type` property. */
export type KnownDaemonEvent = Exclude<NormalizeDaemonEvent<WireDaemonEvent>, { type: "Unknown" }>;

/** Union of all known daemon event `type` names. */
export type KnownDaemonEventType = KnownDaemonEvent["type"];

/** Forward-compatible fallback for unrecognized future daemon events. */
export interface UnknownDaemonEvent {
  type: "Unknown";
  event?: string;
  raw?: Record<string, unknown>;
}

/** Discriminated union of all daemon events emitted over SSE. Narrow on `event.type`. */
export type DaemonEvent = KnownDaemonEvent | UnknownDaemonEvent;

/** Callback invoked for each decoded {@link DaemonEvent}. */
export type DaemonEventHandler = (event: DaemonEvent) => void;

const KNOWN_DAEMON_EVENT_TYPES = new Set<string>([
  "ServerStopping",
  "SyncCompleted",
  "SyncError",
  "NewMessages",
  "PeopleAndTodosArrived",
  "MessageUnsnoozed",
  "ReminderTriggered",
  "LabelCountsUpdated",
  "DraftSyncUpdated",
  "OperationStarted",
  "OperationProgress",
  "OperationCompleted",
  "OperationFailed",
  "OperationCancelled",
  "MutationReconciliationFailed",
  "EventsLagged",
  "ThreadGistReady",
  "ReplyLaterReturned",
  "AssistantUpdated",
  "ModesChanged",
  "ImportantBreakthrough",
  "AccountAddressesChanged",
  "ContactsRefreshed",
  "MailChanged",
]);

/** Type guard checking whether a string matches a known daemon event name. */
export function isKnownDaemonEventType(value: string): value is KnownDaemonEventType {
  return KNOWN_DAEMON_EVENT_TYPES.has(value);
}

/** Normalizes a raw bridge event payload into a {@link DaemonEvent}, wrapping future names as `Unknown`. */
export function normalizeDaemonEvent(payload: Record<string, unknown>): DaemonEvent | undefined {
  const rawType =
    typeof payload.type === "string"
      ? payload.type
      : typeof payload.event === "string"
        ? payload.event
        : undefined;
  if (!rawType) return undefined;
  if (isKnownDaemonEventType(rawType)) {
    return { ...payload, type: rawType } as KnownDaemonEvent;
  }
  return {
    type: "Unknown",
    event: rawType,
    raw: payload,
  };
}
