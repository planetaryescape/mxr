import { useEffect, useId } from "react";
import { create } from "zustand";

export interface OtherKey {
  key: string;
  label: string;
}

interface PageKeysState {
  owner: string | null;
  ids: readonly string[];
  other: OtherKey | null;
  set: (owner: string, ids: readonly string[], other: OtherKey | null) => void;
  clear: (owner: string) => void;
}

const NONE: readonly string[] = [];

export const usePageKeysStore = create<PageKeysState>((set) => ({
  owner: null,
  ids: NONE,
  other: null,
  set: (owner, ids, other) => set({ owner, ids, other }),
  clear: (owner) =>
    set((state) => (state.owner === owner ? { owner: null, ids: NONE, other: null } : state)),
}));

export function usePageKeys(ids: readonly string[], other: OtherKey | null = null): void {
  const owner = useId();
  const key = ids.join("\u0000");
  const otherKey = other?.key ?? "";
  const otherLabel = other?.label ?? "";
  useEffect(() => {
    const { set, clear } = usePageKeysStore.getState();
    if (key)
      set(owner, key.split("\u0000"), otherKey ? { key: otherKey, label: otherLabel } : null);
    else clear(owner);
  }, [key, otherKey, otherLabel, owner]);
  useEffect(() => () => usePageKeysStore.getState().clear(owner), [owner]);
}
