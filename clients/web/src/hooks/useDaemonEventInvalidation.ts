import { type QueryClient, useQueryClient } from "@tanstack/react-query";
import { useCallback, useEffect } from "react";
import { toast } from "sonner";

import {
  invalidateMailQueries,
  onMailChangedEvent,
  reloadStaleMailQueries,
} from "@/features/mail-actions/mailQueryInvalidation";
import { shellKey } from "@/features/mailbox/api";
import { MESSAGES_KEY } from "@/features/messages/api";
import { useDaemonEvents } from "@/hooks/useDaemonEvents";
import { endFirstReads } from "@/api/firstReads";
import { daemonEvents } from "@/lib/ws";
import { readAgainAfterGap } from "@/lib/daemonAvailability";
import { clearOfflineReadCache } from "@/lib/offlineCache";
import { useConnectionStore, type SyncProgress } from "@/state/connectionStore";
import { useLanding } from "@/state/landingStore";

const CLEAR_SYNC_PROGRESS_DELAY_MS = 1_000;
const SHELL_EVENT_SPREAD_MS = 250;
const AFTER_FIRST_READS_MS = 1_000;
const sendsInDoubt = new Set<unknown>();
const pendingShellInvalidation = new WeakMap<QueryClient, ReturnType<typeof setTimeout>>();

function invalidateShellSoon(qc: QueryClient): void {
  if (pendingShellInvalidation.has(qc)) return;
  pendingShellInvalidation.set(
    qc,
    setTimeout(() => {
      pendingShellInvalidation.delete(qc);
      void qc.invalidateQueries({ queryKey: shellKey });
    }, SHELL_EVENT_SPREAD_MS),
  );
}
let clearSyncProgressHandle: ReturnType<typeof setTimeout> | undefined;

export function useDaemonEventInvalidation(): void {
  const qc = useQueryClient();
  useEffect(() => {
    const catchUp = () => {
      if (document.visibilityState === "visible") void reloadStaleMailQueries(qc);
    };
    document.addEventListener("visibilitychange", catchUp);
    return () => document.removeEventListener("visibilitychange", catchUp);
  }, [qc]);
  useEffect(() => {
    let timer: ReturnType<typeof setTimeout> | undefined;
    const stop = daemonEvents.onStatus((status) => {
      if (status.state === "connected" && endFirstReads())
        timer = setTimeout(() => onMailChangedEvent(qc), AFTER_FIRST_READS_MS);
    });
    return () => {
      stop();
      clearTimeout(timer);
    };
  }, [qc]);
  useDaemonEvents(
    useCallback(
      (event) => {
        if ("operation" in event && event.operation === "send_recovery") {
          void qc.invalidateQueries({ queryKey: ["send-outcome"] });
          void qc.invalidateQueries({ queryKey: ["drafts"] });
          const id = `send-recovery:${event.operation_id}`;
          if (event.type === "OperationCompleted") {
            if (sendsInDoubt.delete(event.operation_id)) toast.success("Message sent", { id });
            void invalidateMailQueries(qc);
          } else if (event.type === "OperationFailed") {
            sendsInDoubt.add(event.operation_id);
            toast.error("A message may not have been sent", {
              id,
              description:
                typeof event.error === "string"
                  ? event.error
                  : "Check it in Drafts before you send it again.",
            });
          } else if (event.type === "OperationProgress" && typeof event.message === "string") {
            sendsInDoubt.add(event.operation_id);
            toast.info("Waiting for the mail provider", { id, description: event.message });
          }
          return;
        }
        switch (event.type) {
          case "NewMessages":
            useLanding.getState().land(arrivedIds(event.envelopes));
            onMailChangedEvent(qc);
            break;
          case "MessageUnsnoozed":
          case "MailChanged":
            onMailChangedEvent(qc);
            break;
          case "ModesChanged":
          case "ImportantBreakthrough":
            onMailChangedEvent(qc);
            break;
          case "AccountAddressesChanged":
            onMailChangedEvent(qc);
            void qc.invalidateQueries({ queryKey: ["analytics"] });
            break;
          case "ContactsRefreshed":
            void qc.invalidateQueries({ queryKey: MESSAGES_KEY });
            void qc.invalidateQueries({ queryKey: ["analytics"] });
            break;
          case "LabelCountsUpdated":
            invalidateShellSoon(qc);
            break;
          case "DraftSyncUpdated":
            void qc.invalidateQueries({ queryKey: ["drafts"] });
            void qc.invalidateQueries({ queryKey: ["draft-sync-status", event.draft_id] });
            break;
          case "OperationStarted":
          case "OperationProgress":
            if (isSyncOperationEvent(event)) {
              setSyncProgress({
                account_id: event.account_id ?? "all",
                current: event.current ?? 0,
                total: event.total ?? event.current ?? 1,
              });
            }
            break;
          case "SyncCompleted":
          case "OperationCompleted":
          case "OperationFailed":
          case "OperationCancelled":
            if (event.type !== "SyncCompleted" && !isSyncOperationEvent(event)) break;
            clearSyncProgressSoon();
            onMailChangedEvent(qc);
            break;
          case "SyncError":
            clearSyncProgressSoon();
            void qc.invalidateQueries({ queryKey: shellKey });
            break;
          case "ReminderTriggered":
          case "ReplyLaterReturned":
            onMailChangedEvent(qc);
            break;
          case "MutationReconciliationFailed":
            void invalidateMailQueries(qc);
            if (isReconciliationFailedEvent(event)) {
              toast.error(`Action didn't stick: ${event.error_summary}`);
            }
            break;
          case "EventsLagged":
            void clearOfflineReadCache();
            readAgainAfterGap(qc);
            break;
        }
      },
      [qc],
    ),
  );
}

function arrivedIds(envelopes: unknown): string[] {
  if (!Array.isArray(envelopes)) return [];
  return (envelopes as ReadonlyArray<Record<string, unknown>>)
    .flatMap((envelope) => [envelope.id, envelope.thread_id])
    .filter((id): id is string => typeof id === "string");
}

const SYNC_PROGRESS_STALE_MS = 60_000;

function setSyncProgress(syncProgress: SyncProgress): void {
  if (clearSyncProgressHandle) clearTimeout(clearSyncProgressHandle);
  clearSyncProgressHandle = setTimeout(() => {
    useConnectionStore.getState().setState({ syncProgress: undefined });
    clearSyncProgressHandle = undefined;
  }, SYNC_PROGRESS_STALE_MS);
  useConnectionStore.getState().setState({ syncProgress });
}

function clearSyncProgressSoon(): void {
  if (clearSyncProgressHandle) clearTimeout(clearSyncProgressHandle);
  clearSyncProgressHandle = setTimeout(() => {
    useConnectionStore.getState().setState({ syncProgress: undefined });
    clearSyncProgressHandle = undefined;
  }, CLEAR_SYNC_PROGRESS_DELAY_MS);
}

function isSyncOperationEvent(event: unknown): event is {
  operation: string;
  account_id?: string | null;
  current?: number;
  total?: number | null;
} {
  if (typeof event !== "object" || event === null) return false;
  const candidate = event as Record<string, unknown>;
  return candidate.operation === "sync";
}

function isReconciliationFailedEvent(
  event: unknown,
): event is { client_correlation_id: string; error_summary: string } {
  if (typeof event !== "object" || event === null) return false;
  const candidate = event as Record<string, unknown>;
  return typeof candidate.error_summary === "string";
}
