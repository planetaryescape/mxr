import { getActiveQueryClient } from "@/lib/queryClient";

import { isMailList } from "./mailQueryInvalidation";

export type RestoreLists = () => Promise<void>;

export function snapshotLists(): RestoreLists {
  const qc = getActiveQueryClient();
  if (!qc) return () => Promise.resolve();
  const before = qc.getQueriesData({ predicate: isMailList });
  return async () => {
    await qc.cancelQueries({ predicate: isMailList });
    for (const [key, data] of before) {
      const now = qc.getQueryData(key);
      if (data !== undefined && now !== undefined && now !== data) qc.setQueryData(key, data);
    }
  };
}
