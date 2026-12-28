import { createElement } from "react";
import { toast } from "sonner";

import { UNDO_TOAST_DURATION_MS, UndoLabel } from "@/components/ui/sonner";

import { mxr, NoAnswerError } from "@/api/client";
import { snoozeMessage, undoMutation, unsnoozeMessage } from "@/features/mailbox/api";
import type { MutationResponse } from "@/features/mailbox/types";
import { refuseWhileDaemonDown } from "@/lib/daemonAvailability";
import { plural } from "@/lib/format";
import { beginOwnChange, type ChangeScope, type RunningChange } from "@/state/ownChangeStore";
import { isOvertakenBySend, useUndo } from "@/state/undoStore";
import { doneTitle, verb } from "./actionPastTense";
import { ProgressBar } from "./bulkProgress";
import { JOB_THRESHOLD } from "./mailMutationJobs";
import { snapshotLists, type RestoreLists } from "./listSnapshot";
import { beginMailChange, invalidateMailQueries } from "./mailQueryInvalidation";
import type { MailAction, MailActionPayload } from "./pendingMailOps";
import { asNotice, UndoDetail, type UndoNotice } from "./undoNotice";
import { forgetUndo, recallUndo, rememberSnoozeUndo, rememberUndo } from "./undoMemory";
import { undoAnswered, undoStarted } from "./undosRunning";
import { toneFor, type Verb } from "./verbFeedback";

export const UNDO_WINDOW_MS = 60_000;
const UNDO_RUN_MS = 14 * 60_000;
const UNDO_ANSWER_MS = 20_000;
const UNDO_ANSWER_PER_MESSAGE_MS = 250;
const LARGEST_PART = 500;
const answerWithin = (messages: number) => UNDO_ANSWER_MS + messages * UNDO_ANSWER_PER_MESSAGE_MS;

const ACTIVITY_ACTION: Partial<Record<MailAction, string>> = {
  archive: "mail.archive",
  "read-and-archive": "mail.archive",
  trash: "mail.trash",
  spam: "mail.mark_spam",
  star: "mail.star",
  unstar: "mail.unstar",
  read: "mail.read",
  unread: "mail.unread",
  move: "mail.move",
  route: "mail.move",
};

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
  showUndoing(toastId, count);
  undoStarted(toastId);
  const change = beginMailChange(undefined, { holdLists: true });
  try {
    await undoMutation(mutationId, expiresAt, answerWithin(count)).finally(() => {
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
    const announced = announcedToasts.get(run) ?? `undo-claim-${(pendingSequence += 1)}`;
    showUndoing(announced);
    undoStarted(announced, claimedIds.get(run) ?? []);
    try {
      const undo = await settled;
      if (!undo) {
        if (isStillLoading(announced)) toast.dismiss(announced);
        return false;
      }
      return await undo();
    } finally {
      undoAnswered(announced);
    }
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
      if (undo === null && useUndo.getState().lastUndo === null) forgetUndo();
      settle(undo);
    },
  };
}

function affectedConversationCount(
  conversations: readonly (readonly string[])[] | undefined,
  ids?: readonly string[],
): number | null {
  if (!conversations || conversations.length <= 1) return null;
  if (!ids) return conversations.length;
  const changedSet = new Set(ids);
  return conversations.filter((group) => group.some((id) => changedSet.has(id))).length;
}

function actionObject(
  action: MailAction,
  count: number,
  conversations?: readonly (readonly string[])[],
  changedIds?: readonly string[],
): string {
  const convCount = affectedConversationCount(conversations, changedIds);
  if (action === "snooze" && convCount !== null) {
    return plural(convCount, "conversation");
  }
  if (convCount !== null && convCount > 1 && count !== convCount) {
    return `${plural(count, "message")} in ${plural(convCount, "conversation")}`;
  }
  return plural(count, "message");
}

export function successMessage(
  action: MailAction,
  count: number,
  payload?: MailActionPayload,
  name?: string,
  conversations?: readonly (readonly string[])[],
  changedIds?: readonly string[],
): string {
  const until = action === "snooze" ? payload?.untilLabel : undefined;
  if (name) {
    return until ? `Snoozed until ${until}: ${name}` : `${verb(action, payload)}: ${name}`;
  }
  const object = actionObject(action, count, conversations, changedIds);
  if (until) {
    return count === 1 && !conversations
      ? `Snoozed until ${until}`
      : `Snoozed ${object} until ${until}`;
  }
  return doneTitle(action, payload, object);
}

function alreadyArchived(
  changed: number,
  unchanged: number,
  name?: string,
  conversations?: readonly (readonly string[])[],
  changedIds?: readonly string[],
): string {
  const object = actionObject("archive", changed, conversations, changedIds);
  return changed > 0
    ? `${name ? `Archived: ${name}` : `Archived ${object}`}. ${unchanged.toLocaleString()} already archived`
    : `Already archived: ${name ?? plural(unchanged, "message")}`;
}

export function announceSuccess(
  action: MailAction,
  ids: string[],
  response: MutationResponse,
  claim: () => Promise<boolean>,
  payload?: MailActionPayload,
  name?: string,
  conversations?: readonly (readonly string[])[],
): (() => Promise<boolean>) | null {
  const count = response.result?.succeeded ?? ids.length;
  const unchanged = response.result?.unchanged ?? 0;
  const changed = count - unchanged;
  const changedIds = action === "snooze" ? response.snoozedIds : response.changedIds;
  const message =
    unchanged > 0
      ? alreadyArchived(changed, unchanged, name, conversations, changedIds)
      : successMessage(action, count, payload, name, conversations, changedIds);
  const undoTitle =
    unchanged > 0 && changed > 0
      ? successMessage(action, changed, payload, name, conversations, changedIds)
      : message;
  const mutationId = response.result?.mutation_id;
  const reverse = daemonReverse(response);
  const snooze = snoozeRecord(response);
  return offerUndo(
    action,
    message,
    `mutation-${mutationId ?? ids.join(",")}`,
    reverse,
    claim,
    mutationId ?? undefined,
    response.result?.undo_ids,
    { undoTitle, snooze },
  );
}

function snoozeRecord(response: MutationResponse): SnoozeUndoPayload | undefined {
  const snoozedIds = response.snoozedIds ?? [];
  if (snoozedIds.length === 0) return undefined;
  return {
    ids: snoozedIds,
    before: response.snoozedBefore ?? new Map(),
    wakeTimesLost: response.snoozedBeforeLost === true,
  };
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
    ? (expiresAt, toastId) =>
        undoSnooze(
          snoozedIds,
          response.snoozedBefore,
          expiresAt,
          toastId,
          response.snoozedBeforeLost === true,
        )
    : null;
}

export function keepPartialUndo(
  response: MutationResponse,
  claim: () => Promise<boolean>,
  title: string,
  toastId?: string,
): (() => Promise<boolean>) | null {
  const reverse = daemonReverse(response);
  return reverse
    ? registerUndo(reverse, {
        claim,
        title,
        toastId,
        mutationId: response.result?.mutation_id ?? undefined,
        undoIds: response.result?.undo_ids,
        snooze: snoozeRecord(response),
        restoreSnapshot: true,
      })
    : null;
}

interface SnoozeUndoPayload {
  ids: readonly string[];
  before: ReadonlyMap<string, string>;
  wakeTimesLost?: boolean;
}

interface UndoRegistration {
  claim?: () => Promise<boolean>;
  mutationId?: string;
  undoIds?: readonly string[];
  snooze?: SnoozeUndoPayload;
  toastId?: string;
  title?: string;
  restoreSnapshot?: boolean;
}

export function registerUndo(
  reverse: UndoReverse,
  {
    claim,
    mutationId,
    undoIds = [],
    snooze,
    toastId: shownAs,
    title,
    restoreSnapshot,
  }: UndoRegistration,
): () => Promise<boolean> {
  const toastId = shownAs ?? `undo-of-${(pendingSequence += 1)}`;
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
      toast.dismiss(toastId);
      return false;
    }
    showUndoing(toastId);
    if (title) undoneTitles.set(toastId, title);
    undoStarted(toastId, ids);
    try {
      await restore?.(isOpen);
      const undone = isOpen() && (await reverse(expiresAt, toastId));
      if (undone) change?.forget();
      return undone;
    } finally {
      undoAnswered(toastId);
      undoneTitles.delete(toastId);
      if (isStillLoading(toastId)) toast.dismiss(toastId);
    }
  };
  const store = useUndo.getState();
  const isLast = !claim || store.lastUndo === claim;
  if (claim) store.replaceUndo(claim, undo, mutationId, expiresAt);
  else store.recordUndo(undo, mutationId, expiresAt);
  if (isLast) {
    if (snooze && snooze.ids.length > 0) {
      rememberSnoozeUndo(snooze.ids, snooze.before, expiresAt, snooze.wakeTimesLost);
    } else {
      rememberUndo(mutationId ? [mutationId] : undoIds, expiresAt);
    }
  }
  return undo;
}

async function resolvePendingMutationId(action: string, startedAt: number): Promise<string | null> {
  const expectedAction = ACTIVITY_ACTION[action as MailAction];
  try {
    const response = await mxr().get("/api/v1/admin/activity", {
      params: {
        query: {
          since: Math.max(0, startedAt - 2_000),
          limit: 10,
          ...(expectedAction ? { action: [expectedAction] } : {}),
        },
      },
    });
    const entries =
      response &&
      typeof response === "object" &&
      "entries" in response &&
      Array.isArray(response.entries)
        ? (response.entries as Array<{ mutation_id?: string | null; action?: string }>)
        : [];
    const match = entries.find(
      (entry) =>
        typeof entry.mutation_id === "string" &&
        entry.mutation_id.length > 0 &&
        (!expectedAction || entry.action === expectedAction),
    );
    return match?.mutation_id ?? null;
  } catch {
    return null;
  }
}

export function resumeUndo(): void {
  const kept = recallUndo();
  if (!kept || useUndo.getState().lastUndo) return;
  if (kept.kind === "snooze") {
    const before = new Map(kept.before);
    const undo = async () => {
      if (refuseWhileDaemonDown("undo")) return false;
      forgetUndo();
      useUndo.getState().retireUndo(undo);
      return undoSnooze(kept.ids, before, kept.expiresAt, undefined, kept.wakeTimesLost === true);
    };
    useUndo.getState().recordUndo(undo, undefined, kept.expiresAt);
    return;
  }
  if (kept.kind === "pending") {
    const lookup = resolvePendingMutationId(kept.action, kept.startedAt);
    const undo = async () => {
      if (refuseWhileDaemonDown("undo")) return false;
      forgetUndo();
      useUndo.getState().retireUndo(undo);
      const toastId = `undo-pending-${(pendingSequence += 1)}`;
      showUndoing(toastId);
      undoStarted(toastId);
      try {
        const mutationId = await lookup;
        if (!mutationId) {
          toast.dismiss(toastId);
          toast.info("Nothing to undo", {
            description: "mxr can undo the changes of the last minute.",
          });
          return false;
        }
        return await undoAll([mutationId], kept.expiresAt, false, toastId);
      } finally {
        undoAnswered(toastId);
      }
    };
    useUndo.getState().recordUndo(undo, undefined, kept.expiresAt);
    void lookup.then((mutationId) => {
      if (useUndo.getState().lastUndo !== undo) return;
      if (mutationId) {
        rememberUndo([mutationId], kept.expiresAt);
        useUndo.getState().setLastMutationId(mutationId);
      } else {
        forgetUndo();
        useUndo.getState().retireUndo(undo);
      }
    });
    return;
  }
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
  if (typeof toast.getToasts !== "function") return false;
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
  extra?: { undoTitle?: string; snooze?: SnoozeUndoPayload },
): (() => Promise<boolean>) | null {
  const show = toast[toneFor(kind)];
  const { title, detail } = asNotice(message);
  const pending = pendingToasts.get(claim);
  const id = pending ?? toastId;
  const state = useUndo.getState();
  const overtaken =
    (pending !== undefined && state.lastUndo !== claim) || isOvertakenBySend(state, claim);
  pendingToasts.delete(claim);
  if (!reverse) {
    state.recordNoUndo(claim);
    if (!overtaken) show(title, { id, description: detail, action: undefined });
    return null;
  }
  const undo = registerUndo(reverse, {
    claim,
    mutationId,
    undoIds,
    snooze: extra?.snooze,
    toastId: id,
    title: extra?.undoTitle ?? title,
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
  else showUndoing(toastId);
  undoStarted(toastId);
  const change = beginMailChange(undefined, { holdLists: true });
  const finishBy = Date.now() + UNDO_RUN_MS;
  let lost = partLost;
  const retryable: string[] = [];
  let retryMessage = "";
  try {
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
  } finally {
    undoAnswered(toastId);
  }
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
  wakeTimesLost = false,
): Promise<boolean> {
  showUndoing(toastId);
  undoStarted(toastId, ids);
  const results = await Promise.allSettled(
    ids.map((id) => {
      const until = before.get(id);
      return until
        ? snoozeMessage({ messageId: id, until }, expiresAt)
        : unsnoozeMessage(id, expiresAt);
    }),
  ).finally(() => undoAnswered(toastId));
  const failed = ids.filter((_, index) => results[index]?.status === "rejected");
  await invalidateMailQueries().catch(() => undefined);
  if (failed.length > 0) {
    toast.dismiss(toastId);
    const still = failed.some((id) => before.has(id)) ? "still at the new time" : "still snoozed";
    const description = `${plural(failed.length, "message")} of ${ids.length.toLocaleString()} ${failed.length === 1 ? "is" : "are"} ${still}.`;
    offerRetry(
      (until) => undoSnooze(failed, before, until, undefined, wakeTimesLost),
      description,
      undoDeadline(),
    );
    return false;
  }
  if (wakeTimesLost) {
    toast.info("Returned to Inbox", {
      id: toastId,
      description:
        ids.length === 1
          ? "The email returned to Inbox because the earlier snooze time could not be restored."
          : "These emails returned to Inbox because the earlier snooze times could not be restored.",
      action: undefined,
    });
    return true;
  }
  sayUndone(toastId);
  return true;
}
