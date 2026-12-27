import { createElement } from "react";
import { toast } from "sonner";

import { UNDO_TOAST_DURATION_MS, UndoLabel } from "@/components/ui/sonner";

import { undoMutation, unsnoozeMessage } from "@/features/mailbox/api";
import type { MutationResponse } from "@/features/mailbox/types";
import { refuseWhileDaemonDown } from "@/lib/daemonAvailability";
import { plural } from "@/lib/format";
import { beginOwnChange, type ChangeScope } from "@/state/ownChangeStore";
import { useUndo } from "@/state/undoStore";
import { doneTitle } from "./actionPastTense";
import { snapshotLists, type RestoreLists } from "./listSnapshot";
import { invalidateMailQueries } from "./mailQueryInvalidation";
import type { MailAction, MailActionPayload } from "./pendingMailOps";
import { toneFor, type Verb } from "./verbFeedback";

export const UNDO_WINDOW_MS = 60_000;
const UNDO_RUN_MS = 14 * 60_000;
const SLOW_UNDO_MS = 500;
export type UndoReverse = (expiresAt: number) => Promise<boolean>;

export function undoDeadline(): number {
  return Date.now() + UNDO_WINDOW_MS;
}

export async function performUndo(mutationId: string, expiresAt: number): Promise<boolean> {
  if (Date.now() >= expiresAt || refuseWhileDaemonDown("undo")) return false;
  const toastId = `undo-${mutationId}`;
  const slow = setTimeout(() => toast.loading("Undoing…", { id: toastId }), SLOW_UNDO_MS);
  try {
    await undoMutation(mutationId, expiresAt).finally(() => clearTimeout(slow));
    const undo = useUndo.getState();
    if (undo.lastMutationId === mutationId) undo.recordNoUndo();
    toast.success("Undone", { id: toastId });
    await invalidateMailQueries();
    return true;
  } catch (error) {
    toast.dismiss(toastId);
    const message = error instanceof Error ? error.message : String(error);
    if (!isRetryableUndo(message) || !offerRetry([mutationId], message, undoDeadline())) {
      toast.error("Undo failed", { description: message });
    }
    await invalidateMailQueries().catch(() => undefined);
    return false;
  }
}

const LOST_UNDO = ["window expired", "irreversible", "expired or already undone"];

function isRetryableUndo(message: string): boolean {
  return !LOST_UNDO.some((reason) => message.includes(reason));
}

function offerRetry(
  undoIds: string[],
  description: string,
  expiresAt: number,
  partLost = false,
): boolean {
  const duration = expiresAt - Date.now();
  if (duration <= 0) return false;
  const retry = async () => {
    const expired = Date.now() >= expiresAt;
    if (!expired && refuseWhileDaemonDown("undo")) return false;
    useUndo.getState().retireUndo(retry);
    if (expired) return false;
    return undoIds.length === 1 && !partLost
      ? performUndo(undoIds[0]!, expiresAt)
      : undoAll(undoIds, expiresAt, partLost);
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
const progressToasts = new WeakMap<() => Promise<boolean>, string>();

export interface UndoClaim {
  run: () => Promise<boolean>;
  settle: (undo: (() => Promise<boolean>) | null) => void;
}

export function claimUndo({
  touchesMail = true,
  about,
}: { touchesMail?: boolean; about?: ChangeScope | null } = {}): UndoClaim {
  const change = touchesMail && about !== null ? beginOwnChange(about) : null;
  let settle!: UndoClaim["settle"];
  const settled = new Promise<(() => Promise<boolean>) | null>((resolve) => {
    settle = resolve;
  });
  const run = async () => {
    change?.forget();
    useUndo.getState().retireUndo(run);
    const undo = await settled;
    return undo ? undo() : false;
  };
  if (touchesMail) restores.set(run, snapshotLists());
  useUndo.getState().recordUndo(run);
  return {
    run,
    settle: (undo) => {
      change?.end();
      const unanswered = progressToasts.get(run);
      if (unanswered) toast.dismiss(unanswered);
      progressToasts.delete(run);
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
  return doneTitle(action, payload, plural(count, "message"));
}

function alreadyArchived(changed: number, unchanged: number): string {
  return changed > 0
    ? `Archived ${plural(changed, "message")}. ${unchanged.toLocaleString()} already archived`
    : `Already archived: ${plural(unchanged, "message")}`;
}

export function announceSuccess(
  action: MailAction,
  ids: string[],
  response: MutationResponse,
  claim: () => Promise<boolean>,
  payload?: MailActionPayload,
): (() => Promise<boolean>) | null {
  const count = response.result?.succeeded ?? ids.length;
  const unchanged = response.result?.unchanged ?? 0;
  const message =
    unchanged > 0
      ? alreadyArchived(count - unchanged, unchanged)
      : successMessage(action, count, payload);
  const mutationId = response.result?.mutation_id;
  const reverse = daemonReverse(response);
  return offerUndo(
    action,
    message,
    `mutation-${mutationId ?? ids.join(",")}`,
    reverse ?? (action === "snooze" ? (expiresAt) => wakeSnoozed(ids, expiresAt) : null),
    claim,
    mutationId ?? undefined,
  );
}

function daemonReverse(response: MutationResponse): UndoReverse | null {
  const mutationId = response.result?.mutation_id;
  const jobUndoIds = response.result?.undo_ids ?? [];
  if (mutationId) return (expiresAt) => performUndo(mutationId, expiresAt);
  return jobUndoIds.length > 0 ? (expiresAt) => undoAll(jobUndoIds, expiresAt) : null;
}

export function keepPartialUndo(
  response: MutationResponse,
  claim: () => Promise<boolean>,
): (() => Promise<boolean>) | null {
  const reverse = daemonReverse(response);
  return reverse
    ? registerUndo(reverse, {
        claim,
        mutationId: response.result?.mutation_id ?? undefined,
        restoreSnapshot: true,
      })
    : null;
}

interface UndoRegistration {
  claim?: () => Promise<boolean>;
  mutationId?: string;
  toastId?: string;
  restoreSnapshot?: boolean;
}

export function registerUndo(
  reverse: UndoReverse,
  { claim, mutationId, toastId, restoreSnapshot }: UndoRegistration,
): () => Promise<boolean> {
  const expiresAt = undoDeadline();
  const restore = claim && restoreSnapshot ? restores.get(claim) : undefined;
  const isOpen = () => Date.now() < expiresAt;
  let ran = false;
  const undo = async () => {
    if (ran) return false;
    if (isOpen() && refuseWhileDaemonDown("undo")) return false;
    ran = true;
    useUndo.getState().retireUndo(undo);
    if (toastId !== undefined) toast.dismiss(toastId);
    if (!isOpen()) return false;
    await restore?.(isOpen);
    return isOpen() ? reverse(expiresAt) : false;
  };
  if (!claim || useUndo.getState().lastUndo === claim) {
    useUndo.getState().recordUndo(undo, mutationId, expiresAt);
  }
  return undo;
}

export function adoptToast(claim: UndoClaim, toastId: string): void {
  progressToasts.set(claim.run, toastId);
}

export function offerUndo(
  kind: Verb,
  message: string,
  toastId: string,
  reverse: UndoReverse | null,
  claim: () => Promise<boolean>,
  mutationId?: string,
): (() => Promise<boolean>) | null {
  const show = toast[toneFor(kind)];
  const id = progressToasts.get(claim) ?? toastId;
  progressToasts.delete(claim);
  if (!reverse) {
    if (useUndo.getState().lastUndo === claim) useUndo.getState().recordNoUndo();
    show(message, { id, description: undefined, action: undefined });
    return null;
  }
  const undo = registerUndo(reverse, { claim, mutationId, toastId: id, restoreSnapshot: true });
  show(message, {
    id,
    description: undefined,
    duration: UNDO_TOAST_DURATION_MS,
    action: { label: createElement(UndoLabel), onClick: () => void undo() },
  });
  return undo;
}

export async function undoAll(
  undoIds: string[],
  expiresAt: number,
  partLost = false,
): Promise<boolean> {
  if (Date.now() >= expiresAt || refuseWhileDaemonDown("undo")) return false;
  const toastId = `undo-${undoIds.join(",")}`;
  if (undoIds.length > 1) toast.loading("Undoing…", { id: toastId });
  const finishBy = Date.now() + UNDO_RUN_MS;
  let lost = partLost;
  const retryable: string[] = [];
  let retryMessage = "";
  for (const id of undoIds.toReversed()) {
    try {
      // oxlint-disable-next-line no-await-in-loop
      await undoMutation(id, finishBy);
    } catch (error) {
      const message = error instanceof Error ? error.message : String(error);
      if (isRetryableUndo(message)) {
        retryable.unshift(id);
        retryMessage = message;
      } else {
        lost = true;
      }
    }
  }
  await invalidateMailQueries().catch(() => undefined);
  if (!lost && retryable.length === 0) {
    toast.success("Undone", { id: toastId });
    return true;
  }
  toast.dismiss(toastId);
  if (retryable.length === 0 || !offerRetry(retryable, retryMessage, undoDeadline(), lost))
    toast.error("Part of the batch couldn't be undone", {
      description: "Its undo window may have passed.",
    });
  return false;
}

async function wakeSnoozed(ids: string[], expiresAt: number): Promise<boolean> {
  const results = await Promise.allSettled(ids.map((id) => unsnoozeMessage(id, expiresAt)));
  const failed = results.filter((result) => result.status === "rejected").length;
  await invalidateMailQueries().catch(() => undefined);
  if (failed > 0) {
    toast.error(`Couldn't wake ${plural(failed, "message")}`);
    return false;
  }
  toast.success("Snooze undone");
  return true;
}
