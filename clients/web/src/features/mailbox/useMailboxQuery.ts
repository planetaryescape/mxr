import {
  useInfiniteQuery,
  useQuery,
  useQueryClient,
  type InfiniteData,
} from "@tanstack/react-query";
import { useCallback, useEffect, useRef } from "react";

import { fetchMailbox, fetchShell, mailboxKey, mailboxPageParams, shellKey } from "./api";
import type { MailLens } from "./lenses";
import {
  hasOldPageInView,
  isLastPageOld,
  mergeMailboxPages,
  reloadPages,
  type MailboxPage,
  rowKeyIn,
  type RowKeys,
} from "./mailboxPages";
import type { MessageRowView } from "./types";
import { useUiPrefs } from "@/state/uiPrefsStore";

export interface LoadedPage {
  failed: boolean;
  hasMore: boolean;
}

export function useShellQuery() {
  return useQuery({ queryKey: shellKey, queryFn: fetchShell, staleTime: 30_000 });
}

const TOP: RowKeys = [];

type MailboxData = InfiniteData<MailboxPage, number>;

const MERGE = {
  threads: (data: MailboxData) => mergeMailboxPages(data.pages, "threads"),
  messages: (data: MailboxData) => mergeMailboxPages(data.pages, "messages"),
};

export function useMailboxQuery(lens: MailLens | null) {
  const scope = useUiPrefs((s) => s.accountScope);
  const account = lens?.accountId ?? scope;
  const view = useUiPrefs((s) => s.listMode);
  const params = lens ? mailboxPageParams(lens.params, view, account) : null;
  const queryKey = mailboxKey(params ?? { lens_kind: "inbox" });
  const queryHash = JSON.stringify(queryKey);
  const qc = useQueryClient();
  const shown = useRef<{ queryHash: string; view: RowKeys }>({ queryHash, view: TOP });
  if (shown.current.queryHash !== queryHash) shown.current = { queryHash, view: TOP };
  const reload = useRef<{ from: MailboxData; pages: Map<number, MailboxPage> } | null>(null);
  const readToEnd = useRef(false);
  const readPage = (offset: number) =>
    fetchMailbox({ ...(params ?? { lens_kind: "inbox" }), offset });
  const query = useInfiniteQuery({
    queryKey,
    queryFn: async ({ pageParam }): Promise<MailboxPage> => {
      const held = qc.getQueryData<MailboxData>(queryKey);
      if (!held || held.pages.length === 0) return { ...(await readPage(pageParam)), read: 1 };
      if (pageParam === 0) {
        const toEnd = readToEnd.current;
        readToEnd.current = false;
        const pages = await reloadPages({
          pages: held.pages,
          mode: view,
          view: shown.current.queryHash === queryHash ? shown.current.view : TOP,
          changed: qc.getQueryState(queryKey)?.isInvalidated === true,
          toEnd,
          readPage,
        });
        reload.current = { from: held, pages: byOffset(pages) };
      }
      const reloaded = reload.current?.from === held ? reload.current.pages.get(pageParam) : null;
      if (reloaded) return reloaded;
      return { ...(await readPage(pageParam)), read: held.pages.at(-1)?.read };
    },
    initialPageParam: 0,
    getNextPageParam: (lastPage) =>
      lastPage.mailbox.has_more && typeof lastPage.mailbox.next_offset === "number"
        ? lastPage.mailbox.next_offset
        : undefined,
    select: MERGE[view],
    enabled: params !== null,
    staleTime: 10_000,
    placeholderData: (previous, previousQuery) => {
      const prevParams = previousQuery?.queryKey[1] as
        | {
            lens_kind?: string;
            label_id?: string;
            account?: string | null;
            category_id?: string;
            saved_search?: string;
            sender_email?: string;
          }
        | undefined;
      if (!prevParams || !params) return undefined;
      return prevParams.lens_kind === params.lens_kind &&
        prevParams.label_id === params.label_id &&
        prevParams.account === params.account &&
        prevParams.category_id === params.category_id &&
        prevParams.saved_search === params.saved_search &&
        prevParams.sender_email === params.sender_email
        ? previous
        : undefined;
    },
  });

  const { refetch, fetchNextPage } = query;
  const heldPages = () => qc.getQueryData<MailboxData>(queryKey)?.pages ?? [];
  const readOldPagesInView = () => {
    if (qc.isFetching({ queryKey, exact: true }) > 0) return;
    if (hasOldPageInView(heldPages(), view, shown.current.view)) {
      void refetch({ cancelRefetch: false });
    }
  };
  const latest = useRef({ readOldPagesInView, heldPages });
  latest.current = { readOldPagesInView, heldPages };
  useEffect(() => latest.current.readOldPagesInView(), [query.dataUpdatedAt]);
  const onViewChange = useCallback(
    (rows: readonly MessageRowView[]) => {
      shown.current = { ...shown.current, view: rows.map((row) => rowKeyIn(view, row)) };
      latest.current.readOldPagesInView();
    },
    [view],
  );
  const loadMore = useCallback(async (): Promise<LoadedPage> => {
    if (isLastPageOld(latest.current.heldPages())) {
      readToEnd.current = true;
      const reloaded = await refetch({ cancelRefetch: false });
      const last = latest.current.heldPages().at(-1);
      return { failed: reloaded.isRefetchError, hasMore: last?.mailbox.has_more === true };
    }
    const page = await fetchNextPage({ cancelRefetch: false });
    return { failed: page.isFetchNextPageError, hasMore: page.hasNextPage };
  }, [fetchNextPage, refetch]);
  const hasMore = query.hasNextPage || (query.data !== undefined && isLastPageOld(heldPages()));
  return { query, hasMore, onViewChange, loadMore };
}

function byOffset(pages: readonly MailboxPage[]): Map<number, MailboxPage> {
  const offsets = new Map<number, MailboxPage>();
  let offset: number | null | undefined = 0;
  for (const page of pages) {
    if (typeof offset !== "number") break;
    offsets.set(offset, page);
    offset = page.mailbox.next_offset;
  }
  return offsets;
}
