import { createElement } from "react";
import { toast } from "sonner";

import { UNDO_TOAST_DURATION_MS, UndoLabel } from "@/components/ui/sonner";

import { NoAnswerError } from "@/api/client";
import { snoozeMessage, undoMutation, unsnoozeMessage } from "@/features/mailbox/api";
import type { MutationResponse } from "@/features/mailbox/types";
import { refuseWhileDaemonDown } from "@/lib/daemonAvailability";
import { plural } from "@/lib/format";
import { beginOwnChange, type ChangeScope, type RunningChange } from "@/state/ownChangeStore";
import { useUndo } from "@/state/undoStore";
import { doneTitle, verb } from "./actionPastTense";
import { ProgressBar } from "./bulkProgress";
import { JOB_THRESHOLD } from "./mailMutationJobs";
import { snapshotLists, type RestoreLists } from "./listSnapshot";
import { beginMailChange, invalidateMailQueries } from "./mailQueryInvalidation";
import type { MailAction, MailActionPayload } from "./pendingMailOps";
import { asNotice, UndoDetail, type UndoNotice } from "./undoNotice";
import { forgetUndo, recallUndo, rememberUndo } from "./undoMemory";
import { undoAnswered, undoStarted } from "./undosRunning";
import { toneFor, type Verb } from "./verbFeedback";

export const UNDO_WINDOW_MS = 60_000;
const UNDO_RUN_MS = 14 * 60_000;
const SLOW_UNDO_MS = 500;
const UNDO_ANSWER_MS = 20_000;
const UNDO_ANSWER_PER_MESSAGE_MS = 250;
const LARGEST_PART = 500;
const answerWithin = (messages: number) => UNDO_ANSWER_MS + messages * UNDO_ANSWER_PER_MESSAGE_MS;

export type UndoReverse = (expiresAt: number, toastId?: string) => Promise<boolean>;

export function undoDeadline(): number {
  return Date.now() + UNDO_WINDOW_MS;
}

export async function performUndo(
  mutationId: string,
  expiresAt: number,
  toastId = `undo-${mutationId}`,
  count = 0,
): Promise<boolean> {
  if (Date.now() >= expiresAt || refuseWhileDaemonDown("undo")) return false;
  const slow = setTimeout(() => showUndoing(toastId, count), SLOW_UNDO_MS);
  const change = beginMailChange(undefined, { holdLists: true });
  try {
    await undoMutation(mutationId, expiresAt, answerWithin(count)).finally(() => {
      clearTimeout(slow);
      undoAnswered(toastId);
    });
    const undo = useUndo.getState();
    if (undo.lastUndo && undo.lastMutationId === mutationId) undo.retireUndo(undo.lastUndo);
    sayUndone(toastId);
    await change.settled();
    return true;
  } catch (error) {
    toast.dismiss(toastId);
    change.abandoned();
    const message = error instanceof Error ? error.message : String(error);
    const retry = (until: number) => performUndo(mutationId, until, toastId, count);
    const unanswered = error instanceof NoAnswerError;
    if (
      !isRetryableUndo(message) ||
      !offerRetry(
        retry,
        unanswered ? "The mail may be back already. Check the list before you try again." : message,
        undoDeadline(),
        mutationId,
        unanswered ? "mxr didn't answer the undo" : undefined,
      )
    ) {
      toast.error("Undo failed", {
        description: isRetryableUndo(message)
          ? message
          : "This change was already undone, or it is too late to undo it.",
      });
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
  again: (expiresAt: number) => Promise<boolean>,
  description: string,
  expiresAt: number,
  mutationId?: string,
  title = "Some messages weren't restored",
): boolean {
  const duration = expiresAt - Date.now();
  if (duration <= 0) return false;
  const retry = async () => {
    const expired = Date.now() >= expiresAt;
    if (!expired && refuseWhileDaemonDown("undo")) return false;
    useUndo.getState().retireUndo(retry);
    return expired ? false : again(expiresAt);
  };
  useUndo.getState().recordUndo(retry, mutationId, expiresAt);
  toast.error(title, {
    description,
    duration,
    action: { label: "Retry", onClick: () => void retry() },
  });
  return true;
}

const restores = new WeakMap<() => Promise<boolean>, RestoreLists>();
const pendingToasts = new WeakMap<() => Promise<boolean>, string>();
const announcedToasts = new WeakMap<() => Promise<boolean>, string>();
const undoneTitles = new Map<string, string>();
const claimedChanges = new WeakMap<() => Promise<boolean>, RunningChange>();
const claimedIds = new WeakMap<() => Promise<boolean>, readonly string[]>();
const undoAsked = new WeakMap<() => Promise<boolean>, () => void>();
let pendingSequence = 0;

export interface UndoClaim {
  run: () => Promise<boolean>;
  settle: (undo: (() => Promise<boolean>) | null) => void;
}

export function claimUndo({
  touchesMail = true,
  about,
}: { touchesMail?: boolean; about?: ChangeScope | null } = {}): UndoClaim {
  const restore = touchesMail ? snapshotLists() : null;
  const change = touchesMail && about !== null ? beginOwnChange(about) : null;
  let settle!: UndoClaim["settle"];
  const settled = new Promise<(() => Promise<boolean>) | null>((resolve) => {
    settle = resolve;
  });
  const run = async () => {
    change?.forget();
    useUndo.getState().retireUndo(run);
    undoAsked.get(run)?.();
    const announced = announcedToasts.get(run);
    if (announced) showUndoing(announced);
    const undo = await settled;
    return undo ? undo() : false;
  };
  if (change) claimedChanges.set(run, change);
  if (about?.messageIds) claimedIds.set(run, about.messageIds);
  if (restore) restores.set(run, restore);
  forgetUndo();
  useUndo.getState().recordUndo(run);
  return {
    run,
    settle: (undo) => {
      change?.end();
      const unanswered = pendingToasts.get(run);
      if (unanswered) toast.dismiss(unanswered);
      pendingToasts.delete(run);
      useUndo.getState().retireUndo(run);
      settle(undo);
    },
  };
}

export function successMessage(
  action: MailAction,
  count: number,
  payload?: MailActionPayload,
  name?: string,
): string {
  const until = action === "snooze" ? payload?.untilLabel : undefined;
  if (name) {
    return until ? `Snoozed until ${until}: ${name}` : `${verb(action, payload)}: ${name}`;
  }
  if (until) {
    return count === 1
      ? `Snoozed until ${until}`
      : `Snoozed ${plural(count, "message")} until ${until}`;
  }
  return doneTitle(action, payload, plural(count, "message"));
}

function alreadyArchived(changed: number, unchanged: number, name?: string): string {
  return changed > 0
    ? `${name ? `Archived: ${name}` : `Archived ${plural(changed, "message")}`}. ${unchanged.toLocaleString()} already archived`
    : `Already archived: ${name ?? plural(unchanged, "message")}`;
}

export function announceSuccess(
  action: MailAction,
  ids: string[],
  response: MutationResponse,
  claim: () => Promise<boolean>,
  payload?: MailActionPayload,
  name?: string,
): (() => Promise<boolean>) | null {
  const count = response.result?.succeeded ?? ids.length;
  const unchanged = response.result?.unchanged ?? 0;
  const message =
    unchanged > 0
      ? alreadyArchived(count - unchanged, unchanged, name)
      : successMessage(action, count, payload, name);
  const mutationId = response.result?.mutation_id;
  const reverse = daemonReverse(response);
  return offerUndo(
    action,
    message,
    `mutation-${mutationId ?? ids.join(",")}`,
    reverse,
    claim,
    mutationId ?? undefined,
    response.result?.undo_ids,
  );
}

function daemonReverse(response: MutationResponse): UndoReverse | null {
  const mutationId = response.result?.mutation_id;
  const jobUndoIds = response.result?.undo_ids ?? [];
  const snoozedIds = response.snoozedIds ?? [];
  const count = (response.result?.succeeded ?? 0) - (response.result?.unchanged ?? 0);
  if (mutationId) return (expiresAt, toastId) => performUndo(mutationId, expiresAt, toastId, count);
  if (jobUndoIds.length > 0)
    return (expiresAt, toastId) => undoAll(jobUndoIds, expiresAt, false, toastId);
  return snoozedIds.length > 0
    ? (expiresAt, toastId) => undoSnooze(snoozedIds, response.snoozedBefore, expiresAt, toastId)
    : null;
}

export function keepPartialUndo(
  response: MutationResponse,
  claim: () => Promise<boolean>,
  title: string,
): (() => Promise<boolean>) | null {
  const reverse = daemonReverse(response);
  return reverse
    ? registerUndo(reverse, {
        claim,
        title,
        mutationId: response.result?.mutation_id ?? undefined,
        undoIds: response.result?.undo_ids,
        restoreSnapshot: true,
      })
    : null;
}

interface UndoRegistration {
  claim?: () => Promise<boolean>;
  mutationId?: string;
  undoIds?: readonly string[];
  toastId?: string;
  title?: string;
  restoreSnapshot?: boolean;
}

export function registerUndo(
  reverse: UndoReverse,
  { claim, mutationId, undoIds = [], toastId: shownAs, title, restoreSnapshot }: UndoRegistration,
): () => Promise<boolean> {
  const toastId = shownAs ?? (title ? `undo-of-${(pendingSequence += 1)}` : undefined);
  const expiresAt = undoDeadline();
  const restore = claim && restoreSnapshot ? restores.get(claim) : undefined;
  const change = claim && claimedChanges.get(claim);
  const isOpen = () => Date.now() < expiresAt;
  const ids = (claim && claimedIds.get(claim)) ?? [];
  let ran = false;
  const undo = async () => {
    if (ran) return false;
    if (isOpen() && refuseWhileDaemonDown("undo")) return false;
    ran = true;
    if (useUndo.getState().lastUndo === undo) forgetUndo();
    useUndo.getState().retireUndo(undo);
    if (!isOpen()) {
      if (toastId !== undefined) toast.dismiss(toastId);
      return false;
    }
    if (toastId !== undefined) {
      showUndoing(toastId);
      if (title) undoneTitles.set(toastId, title);
      if (ids.length > 0) undoStarted(toastId, ids);
    }
    try {
      await restore?.(isOpen);
      const undone = isOpen() && (await reverse(expiresAt, toastId));
      if (undone) change?.forget();
      return undone;
    } finally {
      if (toastId !== undefined) {
        undoAnswered(toastId);
        undoneTitles.delete(toastId);
        if (isStillLoading(toastId)) toast.dismiss(toastId);
      }
    }
  };
  const store = useUndo.getState();
  const isLast = !claim || store.lastUndo === claim;
  if (claim) store.replaceUndo(claim, undo, mutationId, expiresAt);
  else store.recordUndo(undo, mutationId, expiresAt);
  if (isLast) rememberUndo(mutationId ? [mutationId] : undoIds, expiresAt);
  return undo;
}

export function resumeUndo(): void {
  const kept = recallUndo();
  if (!kept || useUndo.getState().lastUndo) return;
  const undo = async () => {
    if (refuseWhileDaemonDown("undo")) return false;
    forgetUndo();
    useUndo.getState().retireUndo(undo);
    return undoAll(kept.ids, kept.expiresAt);
  };
  useUndo.getState().recordUndo(undo, kept.ids.at(-1), kept.expiresAt);
}

let undoingToast: string | null = null;

function showUndoing(toastId: string, count = 0): void {
  if (undoingToast !== null && undoingToast !== toastId && isStillLoading(undoingToast))
    toast.dismiss(undoingToast);
  undoingToast = toastId;
  toast.loading(count >= JOB_THRESHOLD ? `Undoing ${plural(count, "message")}…` : "Undoing…", {
    id: toastId,
    description: undefined,
    action: undefined,
  });
}

export function sayUndone(toastId?: string): void {
  toast.success("Undone", {
    id: toastId,
    description: toastId === undefined ? undefined : undoneTitles.get(toastId),
    action: undefined,
  });
}

function showUndoneSoFar(toastId: string, done: number, total: number): void {
  toast.loading("Undoing…", {
    id: toastId,
    description: createElement(ProgressBar, { label: "Undoing", completed: done, total }),
    action: undefined,
  });
}

function isStillLoading(toastId: string): boolean {
  return toast
    .getToasts()
    .some((item) => item.id === toastId && "type" in item && item.type === "loading");
}

export function onUndoAsked(claim: UndoClaim, answer: () => void): void {
  undoAsked.set(claim.run, answer);
}

export function adoptToast(claim: UndoClaim, toastId: string): void {
  pendingToasts.set(claim.run, toastId);
}

export function takeToast(claim: UndoClaim): string | undefined {
  const toastId = pendingToasts.get(claim.run);
  pendingToasts.delete(claim.run);
  return toastId;
}

export function announcePending(kind: Verb, title: string, claim: UndoClaim): void {
  const id = `pending-${(pendingSequence += 1)}`;
  pendingToasts.set(claim.run, id);
  announcedToasts.set(claim.run, id);
  toast[toneFor(kind)](title, undoToast(id, undefined, claim.run, true));
}

function undoToast(
  id: string,
  detail: string | undefined,
  undo: () => Promise<boolean>,
  unanswered = false,
) {
  return {
    id,
    duration: unanswered ? Infinity : UNDO_TOAST_DURATION_MS,
    description: createElement(UndoDetail, {
      detail,
      durationMs: unanswered ? undefined : UNDO_TOAST_DURATION_MS,
    }),
    action: { label: createElement(UndoLabel), onClick: () => void undo() },
  };
}

export function offerUndo(
  kind: Verb,
  message: string | UndoNotice,
  toastId: string,
  reverse: UndoReverse | null,
  claim: () => Promise<boolean>,
  mutationId?: string,
  undoIds?: readonly string[],
): (() => Promise<boolean>) | null {
  const show = toast[toneFor(kind)];
  const { title, detail } = asNotice(message);
  const pending = pendingToasts.get(claim);
  const id = pending ?? toastId;
  const overtaken = pending !== undefined && useUndo.getState().lastUndo !== claim;
  pendingToasts.delete(claim);
  if (!reverse) {
    useUndo.getState().recordNoUndo(claim);
    show(title, { id, description: detail, action: undefined });
    return null;
  }
  const undo = registerUndo(reverse, {
    claim,
    mutationId,
    undoIds,
    toastId: id,
    title,
    restoreSnapshot: true,
  });
  if (!overtaken) show(title, undoToast(id, detail, undo));
  return undo;
}

export async function undoAll(
  undoIds: string[],
  expiresAt: number,
  partLost = false,
  toastId = `undo-${undoIds.join(",")}`,
): Promise<boolean> {
  if (Date.now() >= expiresAt || refuseWhileDaemonDown("undo")) return false;
  if (undoIds.length > 1) showUndoneSoFar(toastId, 0, undoIds.length);
  const change = beginMailChange(undefined, { holdLists: true });
  const finishBy = Date.now() + UNDO_RUN_MS;
  let lost = partLost;
  const retryable: string[] = [];
  let retryMessage = "";
  for (const [at, id] of undoIds.toReversed().entries()) {
    if (undoIds.length > 1) showUndoneSoFar(toastId, at, undoIds.length);
    try {
      // oxlint-disable-next-line no-await-in-loop
      await undoMutation(id, finishBy, answerWithin(LARGEST_PART));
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
  undoAnswered(toastId);
  await change.settled();
  if (!lost && retryable.length === 0) {
    sayUndone(toastId);
    return true;
  }
  toast.dismiss(toastId);
  const retry = (until: number) =>
    retryable.length === 1 && !lost
      ? performUndo(retryable[0]!, until)
      : undoAll(retryable, until, lost);
  if (retryable.length === 0 || !offerRetry(retry, retryMessage, undoDeadline(), retryable.at(-1)))
    toast.error("Part of the batch couldn't be undone", {
      description: "Its undo window may have passed.",
    });
  return false;
}

async function undoSnooze(
  ids: string[],
  before: ReadonlyMap<string, string> = new Map(),
  expiresAt: number,
  toastId = `undo-${ids.join(",")}`,
): Promise<boolean> {
  const slow = setTimeout(() => showUndoing(toastId), ids.length > 1 ? 0 : SLOW_UNDO_MS);
  const results = await Promise.allSettled(
    ids.map((id) => {
      const until = before.get(id);
      return until
        ? snoozeMessage({ messageId: id, until }, expiresAt)
        : unsnoozeMessage(id, expiresAt);
    }),
  ).finally(() => clearTimeout(slow));
  const failed = ids.filter((_, index) => results[index]?.status === "rejected");
  await invalidateMailQueries().catch(() => undefined);
  if (failed.length > 0) {
    toast.dismiss(toastId);
    const still = failed.some((id) => before.has(id)) ? "still at the new time" : "still snoozed";
    const description = `${plural(failed.length, "message")} of ${ids.length.toLocaleString()} ${failed.length === 1 ? "is" : "are"} ${still}.`;
    offerRetry((until) => undoSnooze(failed, before, until), description, undoDeadline());
    return false;
  }
  sayUndone(toastId);
  return true;
}
