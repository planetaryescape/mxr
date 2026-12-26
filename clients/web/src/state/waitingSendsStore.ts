import { create } from "zustand";

export interface WaitingSend {
  id: number;
  summary: string;
  label?: string;
  draftId: string;
  seconds: number;
  deadline: number;
  onUndo: () => void;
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
}

export const useWaitingSends = create<WaitingSendsState>(() => ({
  toastId: null,
  waiting: [],
  settled: [],
}));

export type Leaving = "sending" | "sent";

export const useLeavingDrafts = create<{ drafts: ReadonlyMap<string, Leaving> }>(() => ({
  drafts: new Map(),
}));

export function markLeaving(draftId: string, how: Leaving): void {
  useLeavingDrafts.setState(({ drafts }) => ({ drafts: new Map(drafts).set(draftId, how) }));
}

export function notLeaving(draftId: string): void {
  if (leavingAs(draftId) !== "sending") return;
  useLeavingDrafts.setState(({ drafts }) => ({
    drafts: new Map([...drafts].filter(([id]) => id !== draftId)),
  }));
}

export function leavingAs(draftId: string | null | undefined): Leaving | undefined {
  return draftId ? useLeavingDrafts.getState().drafts.get(draftId) : undefined;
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
