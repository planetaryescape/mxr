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
