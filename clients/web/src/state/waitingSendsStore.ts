import { create } from "zustand";

export interface WaitingSend {
  id: number;
  summary: string;
  label?: string;
  draftId: string;
  replyToMessageId?: string;
  seconds: number;
  deadline: number;
  onUndo: () => void;
  onAskedFor: () => void;
}

export type SendOutcome = "sent" | "stopped";

export interface SettledSend {
  id: number;
  summary: string;
  label?: string;
  outcome: SendOutcome;
}

interface WaitingSendsState {
  toastId: string | null;
  waiting: readonly WaitingSend[];
  settled: readonly SettledSend[];
  askedFor: string | null;
}

export const useWaitingSends = create<WaitingSendsState>(() => ({
  toastId: null,
  waiting: [],
  settled: [],
  askedFor: null,
}));

export type Leaving = "sending" | "handed" | "sent";

interface LeavingMessage {
  draftId: string;
  how: Leaving;
}

export const useLeavingDrafts = create<{
  drafts: ReadonlyMap<string, Leaving>;
  byMessage: ReadonlyMap<string, LeavingMessage>;
}>(() => ({
  drafts: new Map(),
  byMessage: new Map(),
}));

export function markLeaving(draftId: string, how: Leaving, replyToMessageId?: string): void {
  useLeavingDrafts.setState(({ drafts, byMessage }) => {
    const nextDrafts = new Map(drafts).set(draftId, how);
    const nextByMessage = new Map(byMessage);
    if (replyToMessageId) {
      nextByMessage.set(replyToMessageId, { draftId, how });
    } else {
      for (const [messageId, entry] of nextByMessage.entries()) {
        if (entry.draftId === draftId) nextByMessage.set(messageId, { draftId, how });
      }
    }
    return { drafts: nextDrafts, byMessage: nextByMessage };
  });
}

export function notLeaving(draftId: string): void {
  const how = leavingAs(draftId);
  if (!how || how === "sent") return;
  useLeavingDrafts.setState(({ drafts, byMessage }) => ({
    drafts: new Map([...drafts].filter(([id]) => id !== draftId)),
    byMessage: new Map([...byMessage].filter(([, entry]) => entry.draftId !== draftId)),
  }));
}

export function leavingAs(draftId: string | null | undefined): Leaving | undefined {
  return draftId ? useLeavingDrafts.getState().drafts.get(draftId) : undefined;
}

export function leavingForMessage(
  messageId: string | null | undefined,
): LeavingMessage | undefined {
  return messageId ? useLeavingDrafts.getState().byMessage.get(messageId) : undefined;
}

export function useLeavingAs(draftId: string | null | undefined): Leaving | undefined {
  return useLeavingDrafts(({ drafts }) => (draftId ? drafts.get(draftId) : undefined));
}

const stoppedHere = new Set<string>();

export function stopSendHere(draftId: string): void {
  stoppedHere.add(draftId);
}

export function wasStoppedHere(draftId: string): boolean {
  return stoppedHere.delete(draftId);
}
