import type { QueryClient } from "@tanstack/react-query";
import { toast } from "sonner";

import { prepareReviewedSend, retainSendReference } from "@/features/drafts/sendOutcomes";
import { VERB_FEEDBACK } from "@/features/mail-actions/verbFeedback";
import type { WorkspaceBinding } from "@/lib/workspaceOwner";
import { useUndo } from "@/state/undoStore";

import { releaseHeldSend, rememberComposeBinding, sendComposeSession } from "../api";
import { showSendCountdown } from "../SendCountdown";
import { errorMessage } from "./composeDraft";

const KEY = "mxr.pendingSend.";
const LATE_MS = 20_000;

export interface PendingSend {
  draftPath: string;
  draftId: string;
  accountId: string;
  expectedRevision: number;
  operationId: string;
  binding: WorkspaceBinding;
  summary: string;
  deadline: number;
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

export function forgetPendingSend(draftId: string): void {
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
  for (const draftId of waitingDraftIds()) {
    if (navigator.locks) {
      void navigator.locks.request(lockName(draftId), { ifAvailable: true }, (lock) =>
        lock ? carryOn(queryClient, draftId) : undefined,
      );
      continue;
    }
    const send = recallPendingSend(draftId);
    if (send && !useUndo.getState().pendingSendCancel) countDownAgain(queryClient, send);
  }
}

export function takeOverSends(queryClient: QueryClient): () => void {
  if (!navigator.locks) return () => undefined;
  const queued = new Set<string>();
  const stop = new AbortController();
  const onStorage = (event: StorageEvent) => {
    if (!event.key?.startsWith(KEY) || !event.newValue) return;
    const draftId = event.key.slice(KEY.length);
    if (queued.has(draftId)) return;
    queued.add(draftId);
    navigator.locks
      .request(lockName(draftId), { signal: stop.signal }, () => {
        queued.delete(draftId);
        return carryOn(queryClient, draftId);
      })
      .catch(() => queued.delete(draftId));
  };
  window.addEventListener("storage", onStorage);
  return () => {
    stop.abort();
    window.removeEventListener("storage", onStorage);
  };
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

function countDownAgain(queryClient: QueryClient, send: PendingSend): void {
  const left = send.deadline - Date.now();
  if (left < -LATE_MS) {
    forgetPendingSend(send.draftId);
    return;
  }
  rememberComposeBinding(send.draftPath, send.binding);

  const refreshDrafts = () => {
    void queryClient.invalidateQueries({ queryKey: ["drafts"] });
    void queryClient.invalidateQueries({ queryKey: ["scheduled-sends"] });
  };
  const takeBack = async () => {
    window.clearTimeout(timer);
    toast.dismiss(toastId);
    forgetPendingSend(send.draftId);
    useUndo.getState().clearPendingSendCancel(cancel);
    await releaseHeldSend(send.draftId, send.binding);
  };
  const cancel = () => {
    takeBack().then(
      () => {
        refreshDrafts();
        toast.info("Send cancelled", { description: "The message is in Drafts." });
      },
      (error: unknown) =>
        toast.error("Couldn't stop the send", { description: errorMessage(error) }),
    );
  };
  const finish = async () => {
    try {
      await takeBack();
    } catch {
      refreshDrafts();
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
      );
      if (state === "waiting")
        toast.info("Waiting for the mail server", {
          description: "mxr sends your message when the server is back. Do not send it again.",
        });
      else toast.success(VERB_FEEDBACK.send.pastTense);
    } catch (error) {
      toast.error("Check if this was sent", {
        description: `${errorMessage(error)} Look in Drafts before you send it again.`,
      });
    }
    refreshDrafts();
  };
  const seconds = Math.max(1, Math.ceil(left / 1000));
  const toastId = showSendCountdown({ seconds, summary: send.summary, onUndo: cancel });
  const timer = window.setTimeout(() => void finish(), seconds * 1000);
  useUndo.getState().setPendingSendCancel(cancel);
}
