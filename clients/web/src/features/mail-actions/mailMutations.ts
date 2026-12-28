import { toast } from "sonner";

import { usePendingMailOps, type MailAction, type MailActionPayload } from "./pendingMailOps";
import { playMailActionSound } from "@/features/sound/feedback";
import type { MutationResponse } from "@/features/mailbox/types";
import { isDaemonDown, refuseWhileDaemonDown } from "@/lib/daemonAvailability";
import { requestCoordinator } from "@/lib/requestCoordinator";
import { useSelection } from "@/state/selectionStore";
import { useUndo } from "@/state/undoStore";
import { runAction } from "./mailActionRequests";
import { progressTitle } from "./actionPastTense";
import { ArchiveUnsettledError } from "./archiveUnsettled";
import {
  archiveMessagesRecoverably,
  retainedArchive,
  type ArchiveOperation,
} from "./archiveRecovery";
import { forgetBatch, rememberBatch, runningBatches, type RunningBatch } from "./bulkMemory";
import { startBulkProgress, type BulkProgress } from "./bulkProgress";
import { awaitJob, JOB_THRESHOLD, jobCommand, runAsJob } from "./mailMutationJobs";
import { beginMailChange, invalidateMailQueries } from "./mailQueryInvalidation";
import {
  adoptToast,
  announcePending,
  announceSuccess,
  claimUndo,
  keepPartialUndo,
  onUndoAsked,
  successMessage,
  takeToast,
  undoDeadline,
} from "./mailUndo";
import { announceFailure, assertCompleted, failedResponse } from "./mutationFailure";
import { rememberPendingUndo, rememberUndo } from "./undoMemory";
import { undosOf } from "./undosRunning";

export type { MailAction, MailActionPayload };
export { invalidateMailQueries } from "./mailQueryInvalidation";
export { performUndo } from "./mailUndo";

export interface MailMutationOptions {
  payload?: MailActionPayload;
  name?: string;
  conversations?: readonly (readonly string[])[];
  silent?: boolean;
  until?: string;
}

export interface MailMutationOutcome {
  ok: boolean;
  response?: MutationResponse;
  error?: Error;
}

const lastChange = new Map<string, Promise<void>>();

function inOrder<T>(
  ids: readonly string[],
  change: (after: Promise<unknown> | undefined) => Promise<T>,
): Promise<T> {
  const undos = undosOf(ids);
  const earlier = [
    ...(undos ? [undos] : []),
    ...new Set(ids.flatMap((id) => lastChange.get(id) ?? [])),
  ];
  const run = change(earlier.length > 0 ? Promise.allSettled(earlier) : undefined);
  const ended = run.then(
    () => undefined,
    () => undefined,
  );
  for (const id of ids) lastChange.set(id, ended);
  void ended.then(() => {
    for (const id of ids) if (lastChange.get(id) === ended) lastChange.delete(id);
  });
  return run;
}

let opSequence = 0;
const archivesInFlight = new Set<string>();

export async function performMailAction(
  action: MailAction,
  messageIds: string[],
  options: MailMutationOptions = {},
): Promise<MailMutationOutcome> {
  const ids = [...new Set(messageIds)].filter(
    (id) => action !== "archive" || !archivesInFlight.has(id),
  );
  if (ids.length === 0) return { ok: false };
  if (options.silent ? isDaemonDown() : refuseMailActionWhileDaemonDown(action)) {
    return { ok: false };
  }
  const command = action === "archive" ? null : jobCommand(action, ids, options.payload);
  const large = ids.length >= JOB_THRESHOLD;
  return carryOut(action, ids, options, (progress, remember, onAccepted) =>
    inOrder(ids, (after) => {
      if (command && large) {
        const run = () =>
          runAsJob(command, progress?.report, (id) => remember({ kind: "job", id }));
        return after ? after.then(run) : run();
      }
      return requestCoordinator.enqueueMutation(() => {
        progress?.start();
        return runAction(
          action,
          ids,
          options,
          progress?.report,
          (id) => {
            if (large) remember({ kind: "archive", id });
          },
          onAccepted,
        );
      }, after);
    }),
  );
}

export function resumeBulkActions(): void {
  for (const { id, action, ids, payload, work } of runningBatches()) {
    forgetBatch(id);
    const operation = work.kind === "archive" ? retainedArchive(work.id) : undefined;
    if (work.kind === "archive" && !operation) continue;
    void carryOut(action, ids, { payload }, (progress, remember, onAccepted) => {
      remember(work);
      progress?.start();
      return operation
        ? archiveMessagesRecoverably(operation, progress?.report, undefined, undefined, onAccepted)
        : awaitJob(work.id, progress?.report);
    });
  }
}

async function carryOut(
  action: MailAction,
  ids: string[],
  options: MailMutationOptions,
  work: (
    progress: BulkProgress | null,
    remember: (work: RunningBatch["work"]) => void,
    onAccepted: (operation: ArchiveOperation) => void,
  ) => Promise<MutationResponse>,
): Promise<MailMutationOutcome> {
  if (action === "archive") for (const id of ids) archivesInFlight.add(id);
  const opId = `op-${Date.now()}-${(opSequence += 1)}`;
  usePendingMailOps
    .getState()
    .add({ id: opId, action, messageIds: new Set(ids), payload: options.payload });
  if (isDestructive(action)) useSelection.getState().clear();
  const claim = options.silent
    ? null
    : claimUndo({ about: LEAVES_A_LIST.has(action) ? { messageIds: ids } : null });
  if (claim && action !== "snooze") {
    rememberPendingUndo(action, Date.now(), undoDeadline());
  }
  const progress =
    claim && ids.length >= JOB_THRESHOLD
      ? startBulkProgress(
          progressTitle(action, ids.length, options.payload),
          ids.length,
          () => void claim.run(),
          action === "snooze",
        )
      : null;
  if (claim && progress) onUndoAsked(claim, progress.undoWhenDone);
  const finishProgress = () => {
    const toastId = progress?.finish();
    if (claim && toastId) adoptToast(claim, toastId);
  };
  if (claim && !progress) {
    announcePending(
      action,
      successMessage(action, ids.length, options.payload, options.name, options.conversations),
      claim,
    );
  }
  const change = beginMailChange();

  try {
    const response = await work(
      progress,
      (running) => {
        if (!options.silent)
          rememberBatch({
            id: opId,
            action,
            ids,
            payload: options.payload,
            startedAt: Date.now(),
            work: running,
          });
      },
      (operation) => {
        if (claim && useUndo.getState().lastUndo === claim.run && operation.mutation_id) {
          rememberUndo([operation.mutation_id], undoDeadline());
        }
      },
    );
    finishProgress();
    assertCompleted(response, ids.length);
    if (claim)
      claim.settle(
        announceSuccess(
          action,
          ids,
          response,
          claim.run,
          options.payload,
          options.name,
          options.conversations,
        ),
      );
    if (!options.silent) playMailActionSound(action);
    await change.settled(ids);
    return { ok: true, response };
  } catch (caught) {
    change.abandoned();
    const error = caught instanceof Error ? caught : new Error(String(caught));
    finishProgress();
    usePendingMailOps.getState().remove(opId);
    const response = failedResponse(error);
    const changed = (response?.result?.succeeded ?? 0) - (response?.result?.unchanged ?? 0);
    const pendingToastId =
      claim && !(error instanceof ArchiveUnsettledError) ? takeToast(claim) : undefined;
    const stillShown =
      pendingToastId !== undefined &&
      typeof toast.getToasts === "function" &&
      toast.getToasts().some(({ id }) => id === pendingToastId);
    const partialToastId = stillShown ? pendingToastId : `partial-undo-${opId}`;
    const changedIds = action === "snooze" ? response?.snoozedIds : response?.changedIds;
    const undo =
      claim && response
        ? keepPartialUndo(
            response,
            claim.run,
            successMessage(
              action,
              changed,
              options.payload,
              options.name,
              options.conversations,
              changedIds,
            ),
            partialToastId,
          )
        : null;
    claim?.settle(undo);
    announceFailure(action, error, {
      payload: options.payload,
      undo,
      requested: ids.length,
      name: options.name,
      conversations: options.conversations,
      toastId: undo ? partialToastId : pendingToastId,
    });
    const refreshed = invalidateMailQueries().catch(() => undefined);
    if (action === "archive") await refreshed;
    return { ok: false, error, response: response ?? undefined };
  } finally {
    forgetBatch(opId);
    if (action === "archive") for (const id of ids) archivesInFlight.delete(id);
    usePendingMailOps.getState().remove(opId);
  }
}

const DESTRUCTIVE = new Set<MailAction>([
  "archive",
  "trash",
  "spam",
  "read-and-archive",
  "move",
  "route",
  "label-remove",
  "snooze",
]);

const LEAVES_A_LIST = new Set<MailAction>([...DESTRUCTIVE, "labels"]);

export function isDestructive(action: MailAction): boolean {
  return DESTRUCTIVE.has(action);
}

const REFUSED_WHILE_DOWN: Partial<Record<MailAction, string>> = {
  trash: "move to Trash",
  spam: "mark as spam",
  read: "mark as read",
  unread: "mark as unread",
  "read-and-archive": "mark read and archive",
  "label-add": "change labels",
  "label-remove": "change labels",
  labels: "change labels",
};

export function refuseMailActionWhileDaemonDown(action: MailAction): boolean {
  return refuseWhileDaemonDown(REFUSED_WHILE_DOWN[action] ?? action);
}
