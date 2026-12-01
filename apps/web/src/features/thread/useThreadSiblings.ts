import { useCallback, useEffect, useMemo, useRef, useState } from "react";

import type { ReaderNav } from "@/features/mailbox/readerNav";

const LOAD_AHEAD = 3;

export function useThreadSiblings(threadId: string, nav: ReaderNav | null) {
  const siblings = useCallback(() => nav?.threadIds() ?? [], [nav]);
  const position = useMemo(() => {
    const ids = siblings();
    const index = ids.indexOf(threadId);
    return index >= 0 ? { index, total: ids.length, more: nav?.hasMore ?? false } : null;
  }, [nav, threadId, siblings]);

  const askedAt = useRef<number | null>(null);
  useEffect(() => {
    if (!position?.more || position.index < position.total - LOAD_AHEAD) return;
    if (!nav?.loadMore || askedAt.current === position.total) return;
    askedAt.current = position.total;
    nav.loadMore();
  }, [nav, position]);

  const [waitingFrom, setWaitingFrom] = useState<string | null>(null);
  useEffect(() => {
    if (waitingFrom === null) return;
    const ids = siblings();
    const next = waitingFrom === threadId ? ids[ids.indexOf(threadId) + 1] : undefined;
    if (waitingFrom !== threadId || next || !nav?.hasMore) setWaitingFrom(null);
    if (next) nav?.open(next, { focusReader: true });
  }, [nav, siblings, threadId, waitingFrom]);

  const step = useCallback(
    (delta: 1 | -1) => {
      const ids = siblings();
      const index = ids.indexOf(threadId);
      const next = index >= 0 ? ids[index + delta] : undefined;
      if (next) nav?.open(next, { focusReader: true });
      else if (delta === 1 && index >= 0 && nav?.hasMore) {
        setWaitingFrom(threadId);
        nav.loadMore?.();
        return true;
      }
      return Boolean(next);
    },
    [threadId, nav, siblings],
  );

  const leave = useCallback(
    (direction: 1 | -1 = 1) => {
      const ids = siblings();
      const index = ids.indexOf(threadId);
      const next = ids[index + direction] ?? ids[index - direction];
      if (index >= 0 && next && next !== threadId) nav?.open(next, { focusReader: true });
      else nav?.close();
    },
    [threadId, nav, siblings],
  );

  return { position, step, leave };
}
