import { useCallback, useEffect, useRef } from "react";

import { useMailboxPane } from "@/state/mailboxPaneStore";

export function useKeysFollowThread(
  threadId: string | undefined,
): (threadId: string, options?: { focusReader?: boolean }) => void {
  const openedHere = useRef<string | null>(null);
  useEffect(() => {
    const { activePane, setActivePane } = useMailboxPane.getState();
    if (!threadId) {
      openedHere.current = null;
      if (activePane === "reader") setActivePane("mailbox");
    } else if (openedHere.current !== threadId) {
      setActivePane("reader");
    }
  }, [threadId]);
  return useCallback((next, options) => {
    openedHere.current = next;
    useMailboxPane.getState().setActivePane(options?.focusReader === false ? "mailbox" : "reader");
  }, []);
}
