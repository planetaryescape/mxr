import type { QueryClient } from "@tanstack/react-query";

import {
  fetchMailbox,
  mailboxKey,
  mailboxPageParams,
  threadPageQuery,
} from "@/features/mailbox/api";
import { messagesQuery } from "@/features/messages/api";
import { threadContextQuery } from "@/features/thread/context/api";
import { nowQuery } from "@/features/now/api";
import { useUiPrefs } from "@/state/uiPrefsStore";

const DRAW_ONCE_WITHIN_MS = 60;

export async function readFirstPage(queryClient: QueryClient, path: string): Promise<void> {
  const answers = askForPage(queryClient, path);
  if (answers.length === 0) return;
  const late = new Promise((resolve) => setTimeout(resolve, DRAW_ONCE_WITHIN_MS));
  await Promise.race([Promise.all(answers), late]);
}

function askForPage(queryClient: QueryClient, path: string): Promise<void>[] {
  const { accountScope, home, listMode } = useUiPrefs.getState();
  const homePath = home === "inbox" ? "/m/inbox" : "/now";
  const page = path === "/" ? homePath : path;
  if (page === "/now") return [queryClient.prefetchQuery(nowQuery(accountScope))];
  if (page === "/messages" && !window.location.search)
    return [queryClient.prefetchQuery(messagesQuery(accountScope))];
  const openThread = /^\/m\/inbox\/([^/]+)$/.exec(page)?.[1];
  if (page !== "/m/inbox" && !openThread) return [];
  const params = mailboxPageParams({ lens_kind: "inbox" }, listMode, accountScope);
  const list = queryClient.prefetchInfiniteQuery({
    queryKey: mailboxKey(params),
    queryFn: async () => ({ ...(await fetchMailbox({ ...params, offset: 0 })), read: 1 }),
    initialPageParam: 0,
  });
  if (!openThread || window.location.search) return [list];
  const threadId = decodeURIComponent(openThread);
  return [
    list,
    queryClient.prefetchQuery(threadPageQuery(threadId)),
    queryClient.prefetchQuery(threadContextQuery(threadId)),
  ];
}
