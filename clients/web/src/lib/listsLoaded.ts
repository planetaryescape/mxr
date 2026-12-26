import type { QueryFilters } from "@tanstack/react-query";

import { getActiveQueryClient } from "./queryClient";

const WAITS_AT_MOST_MS = 10_000;

export async function listsLoaded(lists: QueryFilters): Promise<void> {
  const qc = getActiveQueryClient();
  const loading = () => (qc?.isFetching(lists) ?? 0) > 0;
  if (!qc || !loading()) return;
  await new Promise<void>((resolve) => {
    const done = () => {
      stop();
      clearTimeout(limit);
      resolve();
    };
    const stop = qc.getQueryCache().subscribe(() => {
      if (!loading()) done();
    });
    const limit = setTimeout(done, WAITS_AT_MOST_MS);
  });
}
