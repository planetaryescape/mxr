import { create } from "zustand";

import { refuseWhileDaemonDown } from "@/lib/daemonAvailability";

type UndoRun = () => Promise<boolean>;

const undoDeadlines = new WeakMap<UndoRun, number>();

interface PendingSendUndo {
  cancel: () => void;
  at: number;
}

export interface UndoState {
  lastMutationId: string | null;
  lastUndo: UndoRun | null;
  lastUndoAt: number;
  pendingSends: readonly PendingSendUndo[];
  recordUndo: (run: UndoRun, mutationId?: string, expiresAt?: number) => void;
  recordNoUndo: () => void;
  retireUndo: (run: UndoRun) => void;
  setLastMutationId: (id: string) => void;
  setLastUndo: (undo: UndoRun | null) => void;
  addPendingSend: (cancel: () => void, askedAt?: number) => void;
  dropPendingSend: (cancel: () => void) => void;
  clear: () => void;
}

export const useUndo = create<UndoState>((set, get) => ({
  lastMutationId: null,
  lastUndo: null,
  lastUndoAt: 0,
  pendingSends: [],
  recordUndo: (run, mutationId, expiresAt) => {
    if (expiresAt === undefined) undoDeadlines.delete(run);
    else undoDeadlines.set(run, expiresAt);
    set({ lastUndo: run, lastUndoAt: Date.now(), lastMutationId: mutationId ?? null });
  },
  recordNoUndo: () => set({ lastUndo: null, lastMutationId: null }),
  retireUndo: (run) => {
    if (get().lastUndo === run) set({ lastUndo: null, lastMutationId: null });
  },
  setLastMutationId: (id) => set({ lastMutationId: id }),
  setLastUndo: (lastUndo) =>
    set({ lastUndo, lastUndoAt: lastUndo ? Date.now() : get().lastUndoAt }),
  addPendingSend: (cancel, askedAt = Date.now()) =>
    set({
      pendingSends: [...get().pendingSends, { cancel, at: askedAt }].toSorted(
        (a, b) => a.at - b.at,
      ),
    }),
  dropPendingSend: (cancel) =>
    set({ pendingSends: get().pendingSends.filter((send) => send.cancel !== cancel) }),
  clear: () => set({ lastMutationId: null, lastUndo: null }),
}));

export function runLatestUndo(): "send" | "mail" | null {
  const state = useUndo.getState();
  let { lastUndo } = state;
  if (lastUndo && Date.now() >= (undoDeadlines.get(lastUndo) ?? Infinity)) {
    state.retireUndo(lastUndo);
    lastUndo = null;
  }
  const send = state.pendingSends.at(-1);
  if (send && (!lastUndo || send.at >= state.lastUndoAt)) {
    send.cancel();
    return "send";
  }
  if (lastUndo) {
    if (!refuseWhileDaemonDown("undo")) void lastUndo();
    return "mail";
  }
  return null;
}
