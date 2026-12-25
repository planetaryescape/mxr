import { useInfiniteQuery, useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useNavigate, useSearch } from "@tanstack/react-router";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { toast } from "sonner";

import {
  createSavedSearch,
  fetchSavedSearches,
  fetchSearch,
  fetchSearchGroups,
  searchGroupsKey,
  searchKey,
  type SearchGroupBy,
  type SearchMode,
} from "./api";
import { SavedSearchManager } from "./SavedSearchManager";
import { SaveSearchDialog } from "./SaveSearchDialog";
import { NoResults, ResultsCleared, SearchStart } from "./SearchEmptyStates";
import type { Scope, SearchUpdate, Verdict } from "./searchRouteParams";
import { SearchToolbar } from "./SearchToolbar";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { fetchAccounts } from "@/features/accounts/api";
import { isRestoredProfile, useRecoveryStatus } from "@/features/recovery/RecoveryNotice";
import { useProjectedGroups } from "@/features/mail-actions/pendingMailOps";
import { ListWithReader } from "@/features/mailbox/ListWithReader";
import { mergeGroups } from "@/features/mailbox/repeatedRows";
import type { MessageRowView } from "@/features/mailbox/types";
import { plural } from "@/lib/format";
import { runReplaceableQuery } from "@/lib/requestCoordinator";
import { useUiPrefs } from "@/state/uiPrefsStore";

const SEARCH_PAGE_LIMIT = 100;
const UNIT: Record<Scope, string> = {
  threads: "conversation",
  messages: "message",
  attachments: "attachment",
  triage: "result",
};
const MODE_PURPOSE: Record<SearchMode, string> = {
  lexical: "Mail with these words.",
  hybrid: "Mail with these words, or words that mean the same.",
  semantic: "Mail that means this, whatever its words.",
};
const SEARCH_LENS = { kind: "search" } as const;

export function SearchResultsRoute() {
  const navigate = useNavigate();
  const qc = useQueryClient();
  const search = useSearch({ from: "/search" });
  const accountScope = useUiPrefs((s) => s.accountScope);
  const q = search.q ?? "";
  const mode = search.mode ?? "lexical";
  const sort = search.sort;
  const scope: Scope = (search.scope as Scope | undefined) ?? "threads";
  const verdict = search.verdict as Verdict | undefined;
  const groupBy = (search.groupBy as SearchGroupBy | undefined) ?? "from";
  const account = search.account ?? accountScope ?? undefined;
  const [draft, setDraft] = useState(q);
  const [saveOpen, setSaveOpen] = useState(false);
  const [manageOpen, setManageOpen] = useState(false);
  const [filtersOpen, setFiltersOpen] = useState(false);
  const [filterFocusRequest, setFilterFocusRequest] = useState(0);
  const inputRef = useRef<HTMLInputElement>(null);

  useEffect(() => setDraft(q), [q]);
  useEffect(() => {
    if (!q) inputRef.current?.focus();
  }, [q]);

  const limit = scope === "triage" ? SEARCH_PAGE_LIMIT : undefined;
  const request = { q, mode, sort, scope, account, limit, verdict };
  const results = useInfiniteQuery({
    queryKey: searchKey(request),
    queryFn: ({ signal, pageParam }) =>
      runReplaceableQuery("search-results", signal, (combined) =>
        fetchSearch({ ...request, offset: pageParam }, { signal: combined }),
      ),
    initialPageParam: 0,
    getNextPageParam: (page) => (page.has_more ? (page.next_offset ?? undefined) : undefined),
    enabled: q.trim().length > 0,
  });
  const facets = useQuery({
    queryKey: searchGroupsKey({ q, mode, sort, scope, account, limit: 12, groupBy }),
    queryFn: ({ signal }) =>
      runReplaceableQuery("search-groups", signal, (combined) =>
        fetchSearchGroups(
          { q, mode, sort, scope, account, limit: 12, groupBy },
          { signal: combined },
        ),
      ),
    enabled: q.trim().length > 0,
  });
  const savedSearches = useQuery({
    queryKey: ["saved-searches"],
    queryFn: fetchSavedSearches,
    staleTime: 60_000,
  });
  const accounts = useQuery({ queryKey: ["accounts"], queryFn: fetchAccounts, staleTime: 60_000 });
  const recoveryStatus = useRecoveryStatus();

  const update = useCallback(
    (next: SearchUpdate) => {
      void navigate({
        to: "/search",
        search: {
          q: next.q ?? q,
          mode: next.mode ?? mode,
          sort: next.sort === null ? undefined : (next.sort ?? sort),
          scope: next.scope ?? scope,
          verdict: next.verdict === null ? undefined : (next.verdict ?? verdict),
          groupBy: next.groupBy ?? groupBy,
          account: next.account === null ? undefined : (next.account ?? search.account),
        },
      });
    },
    [groupBy, mode, navigate, q, scope, search.account, sort, verdict],
  );

  const merged = useMemo(
    () =>
      mergeGroups(
        (results.data?.pages ?? [])
          .flatMap((page) => page.groups)
          .map((group) =>
            scope === "threads"
              ? Object.assign({}, group, { rows: group.rows.map(asConversation) })
              : group,
          ),
        resultKey,
      ),
    [results.data, scope],
  );
  const groups = useProjectedGroups(merged, SEARCH_LENS);
  const loaded = groups.reduce((sum, group) => sum + group.rows.length, 0);
  const searchScope = `search|${q}|${mode}|${scope}|${account ?? "all"}|${verdict ?? "any"}`;
  const [foundFor, setFoundFor] = useState<string | null>(null);
  if (merged.length > 0 && foundFor !== searchScope) setFoundFor(searchScope);
  const total = results.data?.pages[0]?.total ?? loaded;
  const counted =
    scope === "threads" && results.hasNextPage
      ? `${loaded.toLocaleString()}+ conversations`
      : plural(scope === "threads" ? loaded : total, UNIT[scope]);
  const llmCalls = results.data?.pages[0]?.llm_calls;

  const save = useMutation({
    mutationFn: createSavedSearch,
    onSuccess: (_, input) => {
      toast.success(`Saved “${input.name}” to the sidebar`);
      setSaveOpen(false);
      void qc.invalidateQueries({ queryKey: ["saved-searches"] });
      void qc.invalidateQueries({ queryKey: ["shell"] });
    },
    onError: (error) => toast.error("Couldn't save the search", { description: error.message }),
  });

  const realAccounts = (accounts.data?.accounts ?? []).filter(
    (row) => row.enabled !== false || isRestoredProfile(recoveryStatus.data),
  );

  const degraded = results.data?.pages.find((page) => page.degraded)?.degraded;

  const toolbar = (
    <>
      <SearchToolbar
        q={q}
        draft={draft}
        setDraft={setDraft}
        inputRef={inputRef}
        mode={mode}
        sort={sort}
        scope={scope}
        verdict={verdict}
        groupBy={groupBy}
        account={account}
        realAccounts={realAccounts}
        facetGroups={facets.data?.groups}
        update={update}
        filtersOpen={filtersOpen}
        filterFocusRequest={filterFocusRequest}
        onFiltersToggle={() => setFiltersOpen((open) => !open)}
        onSaveClick={() => setSaveOpen(true)}
        onManageClick={() => setManageOpen(true)}
      />
      {degraded ? (
        <p role="status" className="type-meta mt-2 text-text-2">
          {degraded.notice}
        </p>
      ) : null}
    </>
  );

  return (
    <>
      <ListWithReader
        basePath="/search"
        preserveSearch
        selectAllLabel="Select all results"
        title={q.trim() || "Search"}
        purpose={q.trim() ? MODE_PURPOSE[mode] : "Find mail by words or by meaning."}
        meta={
          q && results.isSuccess
            ? `${counted}${scope === "triage" && typeof llmCalls === "number" ? ` · ${plural(llmCalls, "message")} read by the assistant` : ""}`
            : null
        }
        onFilterKey={() => {
          setFiltersOpen(true);
          setFilterFocusRequest((count) => count + 1);
        }}
        toolbar={toolbar}
        groups={groups}
        inboxMark
        scopeKey={`search|${q}|${mode}|${scope}|${account ?? "all"}`}
        status={
          q.trim()
            ? results
            : { isLoading: false, isError: false, error: null, refetch: () => undefined }
        }
        hasMore={results.hasNextPage}
        loadingMore={results.isFetchingNextPage}
        onLoadMore={() =>
          results.fetchNextPage({ cancelRefetch: false }).then((page) => ({
            failed: page.isFetchNextPageError,
            hasMore: page.hasNextPage,
          }))
        }
        empty={
          foundFor === searchScope ? (
            <ResultsCleared />
          ) : q.trim() ? (
            <NoResults q={q} mode={mode} onSearchByMeaning={() => update({ mode: "hybrid" })} />
          ) : (
            <SearchStart
              saved={savedSearches.data?.searches ?? []}
              onRun={(query) => update({ q: query })}
            />
          )
        }
      />

      <Dialog open={saveOpen} onOpenChange={setSaveOpen}>
        <SaveSearchDialog
          q={q}
          pending={save.isPending}
          onCancel={() => setSaveOpen(false)}
          onSave={(name) => save.mutate({ name, query: q, mode })}
        />
      </Dialog>
      <Dialog open={manageOpen} onOpenChange={setManageOpen}>
        <DialogContent className="max-w-xl gap-0 p-0">
          <DialogHeader className="border-b border-border px-4 py-3">
            <DialogTitle>Saved searches</DialogTitle>
            <DialogDescription>Searches you pin come first in the sidebar.</DialogDescription>
          </DialogHeader>
          <div data-touch-pane="" className="max-h-[60vh] overflow-auto">
            <SavedSearchManager
              searches={savedSearches.data?.searches ?? []}
              onChange={() => {
                void qc.invalidateQueries({ queryKey: ["saved-searches"] });
                void qc.invalidateQueries({ queryKey: ["shell"] });
              }}
              onRun={(saved) => {
                setManageOpen(false);
                update({
                  q: saved.query,
                  mode: (saved.search_mode as SearchMode | undefined) ?? mode,
                });
              }}
            />
          </div>
        </DialogContent>
      </Dialog>
    </>
  );
}

function asConversation(row: MessageRowView): MessageRowView {
  return row.kind === "message"
    ? { ...row, kind: "thread", message_ids: row.message_ids ?? [row.id] }
    : row;
}

function resultKey(row: MessageRowView): string {
  return `${row.kind}:${row.kind === "thread" ? row.thread_id : row.id}:${row.attachment_id ?? ""}`;
}
