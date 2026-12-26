import { create } from "zustand";

interface OpenThreadState {
  threadId: string | null;
  leaving: string | null;
  setThreadId: (threadId: string | null) => void;
  leave: (threadId: string) => void;
}

export const useOpenThread = create<OpenThreadState>((set, get) => ({
  threadId: null,
  leaving: null,
  setThreadId: (threadId) => set({ threadId, leaving: null }),
  leave: (threadId) => {
    if (get().threadId === threadId) set({ leaving: threadId });
  },
}));
