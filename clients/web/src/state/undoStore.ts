import { create } from "zustand";

import { refuseWhileDaemonDown } from "@/lib/daemonAvailability";

type UndoRun = () => Promise<boolean>;

const EARLIER_UNDO_MS = 60_000;

interface EarlierUndo {
  run: UndoRun;
  at: number;
  mutationId: string | null;
  expiresAt: number;
}

const undoDeadlines = new WeakMap<UndoRun, number>();
const broughtBackFrom = new WeakMap<UndoRun, number>();

interface PendingSendUndo {
  cancel: () => void;
  at: number;
}

export interface UndoState {
  lastMutationId: string | null;
  lastUndo: UndoRun | null;
  lastUndoAt: number;
  earlier: readonly EarlierUndo[];
  pendingSends: readonly PendingSendUndo[];
  sentAt: number;
  recordUndo: (run: UndoRun, mutationId?: string, expiresAt?: number) => void;
  replaceUndo: (claim: UndoRun, run: UndoRun, mutationId?: string, expiresAt?: number) => void;
  recordNoUndo: (claim?: UndoRun) => void;
  retireUndo: (run: UndoRun) => void;
  setLastMutationId: (id: string) => void;
  setLastUndo: (undo: UndoRun | null) => void;
  addPendingSend: (cancel: () => void, askedAt?: number) => void;
  dropPendingSend: (cancel: () => void) => void;
  noteSent: (askedAt: number) => void;
  clear: () => void;
}

export const useUndo = create<UndoState>((set, get) => ({
  lastMutationId: null,
  lastUndo: null,
  lastUndoAt: 0,
  earlier: [],
  pendingSends: [],
  sentAt: 0,
  recordUndo: (run, mutationId, expiresAt) => {
    setDeadline(run, expiresAt);
    const { lastUndo, lastUndoAt, lastMutationId, earlier } = get();
    set({
      lastUndo: run,
      lastUndoAt: Date.now(),
      lastMutationId: mutationId ?? null,
      earlier:
        lastUndo && lastUndo !== run
          ? [
              ...earlier.filter((entry) => entry.run !== run),
              {
                run: lastUndo,
                at: broughtBackFrom.get(lastUndo) ?? lastUndoAt,
                mutationId: lastMutationId,
                expiresAt: Math.min(
                  undoDeadlines.get(lastUndo) ?? Infinity,
                  (broughtBackFrom.get(lastUndo) ?? lastUndoAt) + EARLIER_UNDO_MS,
                ),
              },
            ]
          : earlier,
    });
  },
  replaceUndo: (claim, run, mutationId, expiresAt) => {
    setDeadline(run, expiresAt);
    if (get().lastUndo === claim) {
      set({ lastUndo: run, lastUndoAt: Date.now(), lastMutationId: mutationId ?? null });
      return;
    }
    set({
      earlier: get().earlier.map((entry) =>
        entry.run === claim
          ? {
              at: entry.at,
              run,
              mutationId: mutationId ?? null,
              expiresAt: Math.min(expiresAt ?? Infinity, Date.now() + EARLIER_UNDO_MS),
            }
          : entry,
      ),
    });
  },
  recordNoUndo: (claim) => {
    const { lastUndo, earlier } = get();
    if (claim === undefined || lastUndo === claim) {
      set({ lastUndo: null, lastMutationId: null, earlier: [] });
      return;
    }
    set({ earlier: earlier.slice(earlier.findIndex((entry) => entry.run === claim) + 1) });
  },
  retireUndo: (run) => {
    const { lastUndo, earlier } = get();
    if (lastUndo !== run) {
      set({ earlier: earlier.filter((entry) => entry.run !== run) });
      return;
    }
    const open = earlier.filter((entry) => Date.now() < entry.expiresAt);
    const next = open.at(-1);
    if (next) {
      undoDeadlines.set(next.run, next.expiresAt);
      broughtBackFrom.set(next.run, next.at);
    }
    set({
      lastUndo: next?.run ?? null,
      lastMutationId: next?.mutationId ?? null,
      earlier: open.slice(0, -1),
    });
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
  noteSent: (askedAt) => set({ sentAt: Math.max(get().sentAt, askedAt) }),
  clear: () => set({ lastMutationId: null, lastUndo: null, earlier: [] }),
}));

function setDeadline(run: UndoRun, expiresAt: number | undefined): void {
  if (expiresAt === undefined) undoDeadlines.delete(run);
  else undoDeadlines.set(run, expiresAt);
}

export function runLatestUndo(): "send" | "sent" | "mail" | null {
  const state = useUndo.getState();
  let { lastUndo } = state;
  if (lastUndo && Date.now() >= (undoDeadlines.get(lastUndo) ?? Infinity)) {
    state.recordNoUndo();
    lastUndo = null;
  }
  const send = state.pendingSends.at(-1);
  const undoAt = lastUndo ? (broughtBackFrom.get(lastUndo) ?? state.lastUndoAt) : 0;
  const { sentAt } = state;
  if (Date.now() - sentAt < EARLIER_UNDO_MS && sentAt >= Math.max(undoAt, send?.at ?? 0)) {
    useUndo.setState({ sentAt: 0 });
    return "sent";
  }
  if (send && (!lastUndo || send.at >= undoAt)) {
    send.cancel();
    return "send";
  }
  if (lastUndo) {
    if (!refuseWhileDaemonDown("undo")) void lastUndo();
    return "mail";
  }
  return null;
}
