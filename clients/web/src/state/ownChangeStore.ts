import { create } from "zustand";

const SETTLES_WITHIN_MS = 60_000;

export interface ChangeScope {
  threadIds?: readonly string[];
  messageIds?: readonly string[];
}

export interface OwnChange extends ChangeScope {
  startedAt: number;
  endedAt: number | null;
}

export interface OpenEmail {
  threadIds: readonly string[];
  messageIds: readonly string[];
  openedAt: number;
}

interface OwnChangeState {
  changes: readonly OwnChange[];
  replace: (from: OwnChange | null, to: OwnChange | null) => void;
}

const recent = (change: OwnChange) =>
  change.endedAt === null || Date.now() - change.endedAt < SETTLES_WITHIN_MS;

export const useOwnChanges = create<OwnChangeState>((set) => ({
  changes: [],
  replace: (from, to) =>
    set((state) => {
      const kept = state.changes.filter((change) => change !== from && recent(change));
      return { changes: to ? [...kept, to] : kept };
    }),
}));

export interface RunningChange {
  end: () => void;
  forget: () => void;
}

export function beginOwnChange(scope: ChangeScope = {}): RunningChange {
  const { replace } = useOwnChanges.getState();
  let change: OwnChange | null = { ...scope, startedAt: Date.now(), endedAt: null };
  replace(null, change);
  const become = (next: OwnChange | null) => {
    if (!change) return;
    replace(change, next);
    change = next;
  };
  return {
    end: () => become(change ? { ...change, endedAt: Date.now() } : null),
    forget: () => become(null),
  };
}

export function changedHere(
  changes: readonly OwnChange[],
  email: OpenEmail,
  { named = false } = {},
): boolean {
  return changes.some((change) => {
    if (!recent(change)) return false;
    if (change.threadIds?.some((id) => email.threadIds.includes(id))) return true;
    if (change.messageIds?.some((id) => email.messageIds.includes(id))) return true;
    if (change.threadIds || (change.messageIds && email.messageIds.length > 0)) return false;
    return !named && change.startedAt >= email.openedAt;
  });
}
