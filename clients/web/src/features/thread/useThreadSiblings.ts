import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { toast } from "sonner";

import { useOpenThread } from "@/state/openThreadStore";
import type { ReaderNav } from "@/features/mailbox/readerNav";

const LOAD_AHEAD = 3;

export const NO_NEXT = "That was the last conversation";

interface Waiting {
  from: string;
  loading: boolean;
}

export function useThreadSiblings(threadId: string, nav: ReaderNav | null) {
  const siblings = useCallback(() => nav?.threadIds() ?? [], [nav]);
  const position = useMemo(() => {
    const ids = siblings();
    const index = ids.indexOf(threadId);
    return index >= 0 ? { index, total: ids.length, more: nav?.hasMore ?? false } : null;
  }, [nav, threadId, siblings]);

  const asked = useRef<string | null>(null);
  useEffect(() => {
    if (!position?.more || position.index < position.total - LOAD_AHEAD) return;
    const list = `${siblings()[0]} ${position.total}`;
    if (!nav?.loadMore || nav.loadingMore || asked.current === list) return;
    asked.current = list;
    nav.loadMore();
  }, [nav, position, siblings]);

  const goTo = useCallback(
    (next: string) => {
      useOpenThread.getState().leave(threadId, next);
      nav?.open(next, { focusReader: true });
    },
    [nav, threadId],
  );

  const [waiting, setWaiting] = useState<Waiting | null>(null);
  useEffect(() => {
    if (!waiting) return;
    const ids = siblings();
    const index = ids.indexOf(threadId);
    const next = index >= 0 ? ids[index + 1] : undefined;
    if (waiting.from !== threadId || index < 0) setWaiting(null);
    else if (next) {
      setWaiting(null);
      goTo(next);
    } else if (nav?.loadingMore) {
      if (!waiting.loading) setWaiting({ ...waiting, loading: true });
    } else if (waiting.loading || !nav?.hasMore) {
      setWaiting(null);
      toast.info(nav?.hasMore ? "Couldn't load more conversations" : NO_NEXT);
    }
  }, [goTo, nav, siblings, threadId, waiting]);

  const step = useCallback(
    (delta: 1 | -1) => {
      const ids = siblings();
      const index = ids.indexOf(threadId);
      const next = index >= 0 ? ids[index + delta] : undefined;
      if (next) goTo(next);
      else if (delta === 1 && index >= 0 && nav?.hasMore && nav.loadMore) {
        setWaiting({ from: threadId, loading: false });
        if (!nav.loadingMore) nav.loadMore();
        return true;
      }
      return Boolean(next);
    },
    [goTo, threadId, nav, siblings],
  );

  const leave = useCallback(
    (direction: 1 | -1 = 1) => {
      const ids = siblings();
      const index = ids.indexOf(threadId);
      const next = ids[index + direction] ?? ids[index - direction];
      if (index >= 0 && next && next !== threadId) goTo(next);
      else nav?.close();
    },
    [goTo, threadId, nav, siblings],
  );

  return { position, step, leave };
}
