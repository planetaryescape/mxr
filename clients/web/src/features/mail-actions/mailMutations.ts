import { usePendingMailOps, type MailAction, type MailActionPayload } from "./pendingMailOps";
import { playMailActionSound } from "@/features/sound/feedback";
import type { MutationResponse } from "@/features/mailbox/types";
import { isDaemonDown, refuseWhileDaemonDown } from "@/lib/daemonAvailability";
import { requestCoordinator } from "@/lib/requestCoordinator";
import { useSelection } from "@/state/selectionStore";
import { runAction } from "./mailActionRequests";
import { progressTitle } from "./actionPastTense";
import { startBulkProgress } from "./bulkProgress";
import { JOB_THRESHOLD, jobCommand, runAsJob } from "./mailMutationJobs";
import { beginMailChange, invalidateMailQueries } from "./mailQueryInvalidation";
import {
  adoptToast,
  announcePending,
  announceSuccess,
  claimUndo,
  keepPartialUndo,
  onUndoAsked,
  successMessage,
} from "./mailUndo";
import { announceFailure, assertCompleted, failedResponse } from "./mutationFailure";

export type { MailAction, MailActionPayload };
export { invalidateMailQueries } from "./mailQueryInvalidation";
export { performUndo } from "./mailUndo";

export interface MailMutationOptions {
  payload?: MailActionPayload;
  name?: string;
  silent?: boolean;
  until?: string;
}

export interface MailMutationOutcome {
  ok: boolean;
  response?: MutationResponse;
  error?: Error;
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
  if (action === "archive") for (const id of ids) archivesInFlight.add(id);
  const opId = `op-${Date.now()}-${(opSequence += 1)}`;
  usePendingMailOps
    .getState()
    .add({ id: opId, action, messageIds: new Set(ids), payload: options.payload });
  if (isDestructive(action)) useSelection.getState().clear();
  const claim = options.silent ? null : claimUndo();
  const command = jobCommand(action, ids, options.payload);
  const large = ids.length >= JOB_THRESHOLD;
  const progress =
    claim && large
      ? startBulkProgress(
          progressTitle(action, ids.length, options.payload),
          ids.length,
          () => void claim.run(),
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
      successMessage(action, ids.length, options.payload, options.name),
      claim,
    );
  }
  const change = beginMailChange();

  try {
    const response =
      action !== "archive" && command && large
        ? await runAsJob(command, progress?.report)
        : await requestCoordinator.enqueueMutation(() => {
            progress?.start();
            return runAction(action, ids, options, progress?.report);
          });
    finishProgress();
    assertCompleted(response, ids.length);
    if (claim)
      claim.settle(
        announceSuccess(action, ids, response, claim.run, options.payload, options.name),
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
    const undo = claim && response ? keepPartialUndo(response, claim.run) : null;
    claim?.settle(undo);
    announceFailure(action, error, options.payload, undo, ids.length);
    const refreshed = invalidateMailQueries().catch(() => undefined);
    if (action === "archive") await refreshed;
    return { ok: false, error, response: response ?? undefined };
  } finally {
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
