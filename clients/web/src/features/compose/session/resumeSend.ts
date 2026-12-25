import type { QueryClient } from "@tanstack/react-query";
import { toast } from "sonner";

import { prepareReviewedSend, retainSendReference } from "@/features/drafts/sendOutcomes";
import { VERB_FEEDBACK } from "@/features/mail-actions/verbFeedback";
import type { WorkspaceBinding } from "@/lib/workspaceOwner";
import { useUndo } from "@/state/undoStore";

import { releaseHeldSend, rememberComposeBinding, sendComposeSession } from "../api";
import { showSendCountdown } from "../SendCountdown";
import { errorMessage } from "./composeDraft";

const KEY = "mxr.pendingSend";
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
const letGo = new Map<string, () => void>();

function shared(): Storage {
  return navigator.locks ? window.localStorage : window.sessionStorage;
}

function holdUntilForgotten(draftId: string): Promise<void> {
  return new Promise((resolve) => letGo.set(draftId, resolve));
}

export function rememberPendingSend(send: PendingSend): void {
  try {
    shared().setItem(KEY, JSON.stringify(send));
  } catch {
    return;
  }
  if (letGo.has(send.draftId)) return;
  void navigator.locks?.request(lockName(send.draftId), () => holdUntilForgotten(send.draftId));
}

export function forgetPendingSend(draftId: string): void {
  letGo.get(draftId)?.();
  letGo.delete(draftId);
  try {
    if (recallPendingSend()?.draftId === draftId) shared().removeItem(KEY);
  } catch {
    return;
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

function recallPendingSend(): PendingSend | null {
  try {
    const kept: unknown = JSON.parse(shared().getItem(KEY) ?? "null");
    return isPendingSend(kept) ? kept : null;
  } catch {
    return null;
  }
}

export function resumeSend(queryClient: QueryClient): void {
  const send = recallPendingSend();
  if (!send || useUndo.getState().pendingSendCancel) return;
  if (!navigator.locks) {
    countDownAgain(queryClient, send);
    return;
  }
  void navigator.locks.request(lockName(send.draftId), { ifAvailable: true }, (lock) => {
    if (!lock || recallPendingSend()?.operationId !== send.operationId) return undefined;
    const held = holdUntilForgotten(send.draftId);
    countDownAgain(queryClient, send);
    return held;
  });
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
