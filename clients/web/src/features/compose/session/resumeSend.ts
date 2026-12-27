import type { QueryClient } from "@tanstack/react-query";
import { toast } from "sonner";

import { prepareReviewedSend, retainSendReference } from "@/features/drafts/sendOutcomes";
import { VERB_FEEDBACK } from "@/features/mail-actions/verbFeedback";
import type { WorkspaceBinding } from "@/lib/workspaceOwner";
import { useUiPrefs } from "@/state/uiPrefsStore";
import { useUndo } from "@/state/undoStore";
import { markLeaving, notLeaving } from "@/state/waitingSendsStore";

import { releaseHeldSend, rememberComposeBinding, sendComposeSession } from "../api";
import { showSendCountdown } from "../SendCountdown";
import { asSentence, errorMessage } from "./composeDraft";
import {
  askToStop,
  askUntilAnswered,
  changedElsewhere,
  stillHeld,
  wasStopped,
  type Released,
} from "./heldSend";

const KEY = "mxr.pendingSend.";
export const CHANGED_IN_ANOTHER_TAB = "You changed this message in another tab. It is in Drafts.";
export const STOPPED_ELSEWHERE =
  "Another tab or device stopped this send. Look for the message in Drafts.";
const LATE_MS = 20_000;
const RELOAD_MS = 3_000;
const SLOW_STOP_MS = 1_000;
const STOP_ANSWER_MS = 20_000;

export interface PendingSend {
  draftPath: string;
  draftId: string;
  accountId: string;
  expectedRevision: number;
  operationId: string;
  binding: WorkspaceBinding;
  summary: string;
  label?: string;
  deadline: number;
  stopping?: boolean;
}

const lockName = (draftId: string) => `mxr.pending-send.${draftId}`;
interface Hold {
  send: PendingSend;
  release: (() => void) | null;
}

const holds = new Map<string, Hold>();

function shared(): Storage {
  return navigator.locks ? window.localStorage : window.sessionStorage;
}

function keep(send: PendingSend): void {
  try {
    shared().setItem(KEY + send.draftId, JSON.stringify(send));
  } catch {
    return;
  }
}

function holdUntilForgotten(hold: Hold): Promise<void> {
  return new Promise((resolve) => {
    hold.release = resolve;
  });
}

export function rememberPendingSend(send: PendingSend): void {
  const held = holds.get(send.draftId);
  if (held) held.send = send;
  if (held || !navigator.locks) {
    keep(send);
    return;
  }
  const hold: Hold = { send, release: null };
  holds.set(send.draftId, hold);
  void navigator.locks.request(lockName(send.draftId), () => {
    if (holds.get(send.draftId) !== hold) return undefined;
    return holdUntilForgotten(hold);
  });
  keep(send);
}

const stopping = new Set<string>();

function warnWhileStopping(event: BeforeUnloadEvent): void {
  if (stopping.size > 0) event.preventDefault();
}

export function rememberStop(send: PendingSend): void {
  stopping.add(send.draftId);
  window.addEventListener("beforeunload", warnWhileStopping);
  rememberPendingSend({ ...send, stopping: true });
}

export function sayWhileStopping(
  draftId: string,
  aboutTyping: () => string | undefined = () => undefined,
  onLate: () => void = () => undefined,
): () => boolean {
  const id = `stopping-${draftId}`;
  let said = false;
  const say = (description?: string) => {
    said = true;
    toast.info("Stopping the send", { id, description, duration: Infinity });
  };
  const slow = window.setTimeout(() => say(aboutTyping()), SLOW_STOP_MS);
  const late = window.setTimeout(() => {
    onLate();
    say("mxr isn't answering. Keep this page open. The send stops when mxr is back.");
  }, STOP_ANSWER_MS);
  return () => {
    window.clearTimeout(slow);
    window.clearTimeout(late);
    if (said) toast.dismiss(id);
    return said;
  };
}

export function isStopped(released: Released): boolean {
  return released === "here" || released === "stopped";
}

export function tellNotStopped(released: Released): void {
  if (released === "daemon")
    toast.error("Too late to stop it", { description: "mxr had already started to send it." });
  else
    toast.error("Couldn't stop the send", {
      description: "mxr refused the stop. Look for the message in Drafts.",
    });
}

export function forgetPendingSend(draftId: string): void {
  stopping.delete(draftId);
  try {
    shared().removeItem(KEY + draftId);
  } catch {
    return;
  } finally {
    holds.get(draftId)?.release?.();
    holds.delete(draftId);
  }
}

function isPendingSend(value: unknown): value is PendingSend {
  if (typeof value !== "object" || value === null) return false;
  const send = value as Partial<Record<keyof PendingSend, unknown>>;
  const texts = [send.draftPath, send.draftId, send.accountId, send.operationId, send.summary];
  return (
    texts.every((text) => typeof text === "string") &&
    (send.label === undefined || typeof send.label === "string") &&
    (send.stopping === undefined || typeof send.stopping === "boolean") &&
    typeof send.expectedRevision === "number" &&
    typeof send.deadline === "number" &&
    typeof send.binding === "object" &&
    send.binding !== null
  );
}

function recallPendingSend(draftId: string): PendingSend | null {
  try {
    const kept: unknown = JSON.parse(shared().getItem(KEY + draftId) ?? "null");
    return isPendingSend(kept) && kept.draftId === draftId ? kept : null;
  } catch {
    return null;
  }
}

function waitingDraftIds(): string[] {
  try {
    const storage = shared();
    return Array.from({ length: storage.length }, (_, at) => storage.key(at) ?? "")
      .filter((key) => key.startsWith(KEY))
      .map((key) => key.slice(KEY.length));
  } catch {
    return [];
  }
}

export function resumeSend(queryClient: QueryClient): void {
  const countingHere = useUndo.getState().pendingSends.length > 0;
  for (const draftId of waitingDraftIds()) {
    if (navigator.locks) {
      void navigator.locks.request(lockName(draftId), { ifAvailable: true }, (lock) =>
        lock ? carryOn(queryClient, draftId) : undefined,
      );
      continue;
    }
    const send = recallPendingSend(draftId);
    if (send && !countingHere && !stopping.has(draftId)) countDownAgain(queryClient, send);
  }
}

export function takeOverSends(queryClient: QueryClient): () => void {
  if (!navigator.locks) return () => undefined;
  const followed = new Set<string>();
  const stop = new AbortController();

  const follow = async (draftId: string): Promise<void> => {
    if (stop.signal.aborted || !recallPendingSend(draftId)) return;
    await navigator.locks.request(lockName(draftId), { signal: stop.signal }, () => undefined);
    await timeForItsTabToReload();
    if (stop.signal.aborted) return;
    await navigator.locks.request(lockName(draftId), { ifAvailable: true }, (lock) =>
      lock ? carryOn(queryClient, draftId) : undefined,
    );
    await follow(draftId);
  };
  const start = (draftId: string) => {
    if (followed.has(draftId)) return;
    followed.add(draftId);
    void follow(draftId)
      .catch(() => undefined)
      .finally(() => followed.delete(draftId));
  };
  const onStorage = (event: StorageEvent) => {
    if (event.key?.startsWith(KEY) && event.newValue) start(event.key.slice(KEY.length));
  };

  waitingDraftIds().forEach(start);
  window.addEventListener("storage", onStorage);
  return () => {
    stop.abort();
    window.removeEventListener("storage", onStorage);
  };
}

function timeForItsTabToReload(): Promise<void> {
  return new Promise((resolve) => {
    window.setTimeout(resolve, RELOAD_MS);
  });
}

function carryOn(queryClient: QueryClient, draftId: string): Promise<void> | undefined {
  const send = recallPendingSend(draftId);
  if (!send) return undefined;
  const hold: Hold = { send, release: null };
  const held = holdUntilForgotten(hold);
  holds.set(send.draftId, hold);
  countDownAgain(queryClient, send);
  return held;
}

function refreshDrafts(queryClient: QueryClient): void {
  void queryClient.invalidateQueries({ queryKey: ["drafts"] });
  void queryClient.invalidateQueries({ queryKey: ["scheduled-sends"] });
}

async function stopAgain(
  queryClient: QueryClient,
  send: PendingSend,
  tellBesideOthers: (outcome: "stopped") => boolean = () => false,
): Promise<void> {
  rememberStop(send);
  markLeaving(send.draftId, "sending");
  const done = sayWhileStopping(send.draftId);
  const released = await askUntilAnswered(() => askToStop(send.draftId, send.binding));
  done();
  forgetPendingSend(send.draftId);
  notLeaving(send.draftId);
  refreshDrafts(queryClient);
  if (!isStopped(released)) tellNotStopped(released);
  else if (!tellBesideOthers("stopped"))
    toast.info("Send cancelled", { description: "The message is in Drafts." });
}

function countDownAgain(queryClient: QueryClient, send: PendingSend): void {
  if (send.stopping) {
    void stopAgain(queryClient, send);
    return;
  }
  const left = send.deadline - Date.now();
  if (left < -LATE_MS) {
    forgetPendingSend(send.draftId);
    return;
  }
  rememberComposeBinding(send.draftPath, send.binding);
  markLeaving(send.draftId, "sending");

  let askedAt = send.deadline - useUiPrefs.getState().undoSendSeconds * 1000;
  const stopCounting = () => {
    window.clearTimeout(timer);
    countdown.close();
    useUndo.getState().dropPendingSend(cancel);
  };
  const cancel = () => {
    stopCounting();
    void stopAgain(queryClient, send, countdown.tellBesideOthers);
  };
  const finish = async () => {
    stopCounting();
    forgetPendingSend(send.draftId);
    if (!(await stillHeld(send.draftId, send.binding))) {
      refreshDrafts(queryClient);
      return;
    }
    try {
      const reference = await prepareReviewedSend(send);
      retainSendReference({
        binding: reference.binding,
        operationId: reference.operationId,
        accountId: reference.accountId,
        draftId: reference.draftId,
      });
      const { state } = await sendComposeSession(
        send.draftPath,
        send.accountId,
        undefined,
        send.expectedRevision,
        reference.operationId,
        true,
      );
      if (state === "waiting")
        toast.info("Waiting for the mail server", {
          description: "mxr sends your message when the server is back. Do not send it again.",
        });
      else {
        markLeaving(send.draftId, "sent");
        useUndo.getState().noteSent(askedAt);
        if (!countdown.tellBesideOthers("sent")) toast.success(VERB_FEEDBACK.send.pastTense);
      }
    } catch (error) {
      if (wasStopped(error)) {
        toast.warning("Not sent", { description: STOPPED_ELSEWHERE });
        refreshDrafts(queryClient);
        return;
      }
      await releaseHeldSend(send.draftId, send.binding).catch(() => undefined);
      if (changedElsewhere(error)) {
        toast.warning("Not sent", { description: CHANGED_IN_ANOTHER_TAB });
        refreshDrafts(queryClient);
        return;
      }
      toast.error("Check if this was sent", {
        description: `${asSentence(errorMessage(error))} Look in Drafts before you send it again.`,
      });
    }
    refreshDrafts(queryClient);
  };
  const seconds = Math.max(1, Math.ceil(left / 1000));
  const countdown = showSendCountdown({
    seconds,
    summary: send.summary,
    label: send.label,
    draftId: send.draftId,
    deadline: send.deadline,
    onUndo: cancel,
    onAskedFor: () => {
      askedAt = Date.now();
      useUndo.getState().addPendingSend(cancel, askedAt);
    },
  });
  const timer = window.setTimeout(
    () => void finish().finally(() => notLeaving(send.draftId)),
    seconds * 1000,
  );
  useUndo.getState().addPendingSend(cancel, askedAt);
}
