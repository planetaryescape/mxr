import { createElement } from "react";
import { toast } from "sonner";

import { UNDO_TOAST_DURATION_MS, UndoLabel } from "@/components/ui/sonner";

import { undoMutation, unsnoozeMessage } from "@/features/mailbox/api";
import type { MutationResponse } from "@/features/mailbox/types";
import { refuseWhileDaemonDown } from "@/lib/daemonAvailability";
import { plural } from "@/lib/format";
import { useUndo } from "@/state/undoStore";
import { verb } from "./actionPastTense";
import { snapshotLists, type RestoreLists } from "./listSnapshot";
import { invalidateMailQueries } from "./mailQueryInvalidation";
import type { MailAction, MailActionPayload } from "./pendingMailOps";
import { toneFor, type Verb } from "./verbFeedback";

const UNDO_WINDOW_MS = 60_000;

export async function performUndo(
  mutationId: string,
  expiresAt = Date.now() + UNDO_WINDOW_MS,
): Promise<boolean> {
  if (Date.now() >= expiresAt || refuseWhileDaemonDown("undo")) return false;
  try {
    await undoMutation(mutationId);
    const undo = useUndo.getState();
    if (undo.lastMutationId === mutationId) undo.recordNoUndo();
    toast.success("Undone");
    await invalidateMailQueries();
    return true;
  } catch (error) {
    const message = error instanceof Error ? error.message : String(error);
    if (!isRetryableUndo(message) || !offerRetry([mutationId], message, expiresAt)) {
      toast.error("Undo failed", { description: message });
    }
    await invalidateMailQueries().catch(() => undefined);
    return false;
  }
}

function isRetryableUndo(message: string): boolean {
  return message.includes("can be retried with the same undo");
}

function offerRetry(undoIds: string[], description: string, expiresAt: number): boolean {
  const duration = expiresAt - Date.now();
  if (duration <= 0) return false;
  const retry = async () => {
    const expired = Date.now() >= expiresAt;
    if (!expired && refuseWhileDaemonDown("undo")) return false;
    useUndo.getState().retireUndo(retry);
    if (expired) return false;
    return undoIds.length === 1 ? performUndo(undoIds[0]!, expiresAt) : undoAll(undoIds, expiresAt);
  };
  useUndo.getState().recordUndo(retry, undoIds.at(-1), expiresAt);
  toast.error("Some messages weren't restored", {
    description,
    duration,
    action: { label: "Retry", onClick: () => void retry() },
  });
  return true;
}

const restores = new WeakMap<() => Promise<boolean>, RestoreLists>();

interface UndoClaim {
  run: () => Promise<boolean>;
  settle: (undo: (() => Promise<boolean>) | null) => void;
}

export function claimUndo({ touchesMail = true } = {}): UndoClaim {
  let settle!: UndoClaim["settle"];
  const settled = new Promise<(() => Promise<boolean>) | null>((resolve) => {
    settle = resolve;
  });
  const run = async () => {
    useUndo.getState().retireUndo(run);
    const undo = await settled;
    return undo ? undo() : false;
  };
  if (touchesMail) restores.set(run, snapshotLists());
  useUndo.getState().recordUndo(run);
  return {
    run,
    settle: (undo) => {
      useUndo.getState().retireUndo(run);
      settle(undo);
    },
  };
}

function successMessage(action: MailAction, count: number, payload?: MailActionPayload): string {
  const until = action === "snooze" ? payload?.untilLabel : undefined;
  if (until) {
    return count === 1
      ? `Snoozed until ${until}`
      : `Snoozed ${plural(count, "message")} until ${until}`;
  }
  return `${verb(action, payload)} ${plural(count, "message")}`;
}

export function announceSuccess(
  action: MailAction,
  ids: string[],
  response: MutationResponse,
  claim: () => Promise<boolean>,
  payload?: MailActionPayload,
): (() => Promise<boolean>) | null {
  const count = response.result?.succeeded ?? ids.length;
  const message = successMessage(action, count, payload);
  const mutationId = response.result?.mutation_id;
  const expiresAt = Date.now() + UNDO_WINDOW_MS;
  const reverse = daemonReverse(response, expiresAt);
  return offerUndo(
    action,
    message,
    `mutation-${mutationId ?? ids.join(",")}`,
    reverse ?? (action === "snooze" ? () => wakeSnoozed(ids) : null),
    claim,
    mutationId,
    reverse ? expiresAt : undefined,
  );
}

function daemonReverse(
  response: MutationResponse,
  expiresAt: number,
): (() => Promise<boolean>) | null {
  const mutationId = response.result?.mutation_id;
  const jobUndoIds = response.result?.undo_ids ?? [];
  if (mutationId) return () => performUndo(mutationId, expiresAt);
  return jobUndoIds.length > 0 ? () => undoAll(jobUndoIds, expiresAt) : null;
}

export function keepPartialUndo(
  response: MutationResponse,
  claim: () => Promise<boolean>,
): (() => Promise<boolean>) | null {
  const expiresAt = Date.now() + UNDO_WINDOW_MS;
  const reverse = daemonReverse(response, expiresAt);
  if (!reverse) return null;
  const undo = prepareUndo(reverse, claim, expiresAt);
  if (useUndo.getState().lastUndo === claim) {
    useUndo.getState().recordUndo(undo, response.result?.mutation_id ?? undefined, expiresAt);
  }
  return undo;
}

function prepareUndo(
  reverse: () => Promise<boolean>,
  claim: () => Promise<boolean>,
  expiresAt = Infinity,
  toastId?: string,
): () => Promise<boolean> {
  const canRestore = () => Date.now() < expiresAt;
  const undo = async () => {
    if (canRestore() && refuseWhileDaemonDown("undo")) return false;
    useUndo.getState().retireUndo(undo);
    if (toastId !== undefined) toast.dismiss(toastId);
    if (!canRestore()) return false;
    await restores.get(claim)?.(canRestore);
    return canRestore() ? reverse() : false;
  };
  return undo;
}

export function offerUndo(
  kind: Verb,
  message: string,
  toastId: string,
  reverse: (() => Promise<boolean>) | null,
  claim: () => Promise<boolean>,
  mutationId?: string,
  expiresAt?: number,
): (() => Promise<boolean>) | null {
  const undo = reverse ? prepareUndo(reverse, claim, expiresAt, toastId) : null;
  const newest = useUndo.getState().lastUndo === claim;
  const show = toast[toneFor(kind)];
  if (!undo) {
    if (newest) useUndo.getState().recordNoUndo();
    show(message);
    return null;
  }
  if (newest) useUndo.getState().recordUndo(undo, mutationId, expiresAt);
  show(message, {
    id: toastId,
    duration: UNDO_TOAST_DURATION_MS,
    action: { label: createElement(UndoLabel), onClick: () => void undo() },
  });
  return undo;
}

export async function undoAll(
  undoIds: string[],
  expiresAt = Date.now() + UNDO_WINDOW_MS,
): Promise<boolean> {
  let ok = true;
  const retryable: string[] = [];
  let retryMessage = "";
  for (const id of undoIds.toReversed()) {
    if (Date.now() >= expiresAt) {
      ok = false;
      break;
    }
    try {
      // oxlint-disable-next-line no-await-in-loop
      await undoMutation(id);
    } catch (error) {
      ok = false;
      const message = error instanceof Error ? error.message : String(error);
      if (isRetryableUndo(message)) {
        retryable.unshift(id);
        retryMessage = message;
      }
    }
  }
  await invalidateMailQueries().catch(() => undefined);
  if (ok) toast.success("Undone");
  else if (retryable.length === 0 || !offerRetry(retryable, retryMessage, expiresAt))
    toast.error("Part of the batch couldn't be undone", {
      description: "Its undo window may have passed.",
    });
  return ok;
}

async function wakeSnoozed(ids: string[]): Promise<boolean> {
  const results = await Promise.allSettled(ids.map((id) => unsnoozeMessage(id)));
  const failed = results.filter((result) => result.status === "rejected").length;
  await invalidateMailQueries().catch(() => undefined);
  if (failed > 0) {
    toast.error(`Couldn't wake ${plural(failed, "message")}`);
    return false;
  }
  toast.success("Snooze undone");
  return true;
}
