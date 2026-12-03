import { getActiveQueryClient } from "@/lib/queryClient";

import { isMailList } from "./mailQueryInvalidation";

export type RestoreLists = (canRestore: () => boolean) => Promise<void>;

export function snapshotLists(): RestoreLists {
  const qc = getActiveQueryClient();
  if (!qc) return () => Promise.resolve();
  const before = qc.getQueriesData({ predicate: isMailList });
  return async (canRestore) => {
    await qc.cancelQueries({ predicate: isMailList });
    if (!canRestore()) {
      void qc.invalidateQueries({ predicate: isMailList }).catch(() => undefined);
      return;
    }
    for (const [key, data] of before) {
      const now = qc.getQueryData(key);
      if (data !== undefined && now !== undefined && now !== data) qc.setQueryData(key, data);
    }
  };
}
