import { create } from "zustand";

interface OpenThreadState {
  threadId: string | null;
  leaving: string | null;
  opening: string | null;
  setThreadId: (threadId: string | null) => void;
  leave: (threadId: string, next: string) => void;
}

export const useOpenThread = create<OpenThreadState>((set, get) => ({
  threadId: null,
  leaving: null,
  opening: null,
  setThreadId: (threadId) => set({ threadId, leaving: null, opening: null }),
  leave: (threadId, next) => {
    if (get().threadId === threadId) set({ leaving: threadId, opening: next });
  },
}));
