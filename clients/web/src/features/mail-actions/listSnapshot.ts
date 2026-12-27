import { getActiveQueryClient } from "@/lib/queryClient";

import { useOwnChanges } from "@/state/ownChangeStore";

import { isMailList } from "./mailQueryInvalidation";

export type RestoreLists = (canRestore: () => boolean) => Promise<void>;

export function snapshotLists(): RestoreLists {
  const qc = getActiveQueryClient();
  if (!qc) return () => Promise.resolve();
  const { changes } = useOwnChanges.getState();
  const showsEveryChange = (loadedAt: number) =>
    changes.every((change) => change.endedAt !== null && change.endedAt < loadedAt);
  const before = new Map(
    qc
      .getQueryCache()
      .findAll({ predicate: isMailList })
      .filter(({ state }) => showsEveryChange(state.dataUpdatedAt))
      .map(({ queryHash, queryKey, state }) => [queryHash, { queryKey, data: state.data }]),
  );
  return async (canRestore) => {
    await qc.cancelQueries({ predicate: ({ queryHash }) => before.has(queryHash) });
    if (!canRestore()) {
      void qc.invalidateQueries({ predicate: isMailList }).catch(() => undefined);
      return;
    }
    for (const { queryKey: key, data } of before.values()) {
      const now = qc.getQueryData(key);
      if (data !== undefined && now !== undefined && now !== data) qc.setQueryData(key, data);
    }
  };
}
