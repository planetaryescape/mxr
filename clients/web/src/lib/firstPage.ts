import type { QueryClient } from "@tanstack/react-query";

import { fetchMailbox, mailboxKey, mailboxPageParams } from "@/features/mailbox/api";
import { messagesQuery } from "@/features/messages/api";
import { nowQuery } from "@/features/now/api";
import { useUiPrefs } from "@/state/uiPrefsStore";

export function readFirstPage(queryClient: QueryClient, path: string): void {
  const { accountScope, home, listMode } = useUiPrefs.getState();
  const homePath = home === "inbox" ? "/m/inbox" : "/now";
  const page = path === "/" ? homePath : path;
  if (page === "/now") void queryClient.prefetchQuery(nowQuery(accountScope));
  if (page === "/messages" && !window.location.search)
    void queryClient.prefetchQuery(messagesQuery(accountScope));
  if (page === "/m/inbox") {
    const params = mailboxPageParams({ lens_kind: "inbox" }, listMode, accountScope);
    void queryClient.prefetchInfiniteQuery({
      queryKey: mailboxKey(params),
      queryFn: async () => ({ ...(await fetchMailbox({ ...params, offset: 0 })), read: 1 }),
      initialPageParam: 0,
    });
  }
}
