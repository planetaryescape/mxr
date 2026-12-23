import { mxr } from "@/api/client";
import type { components } from "@/api/generated";
import type { MailboxResponse, SearchDegraded } from "@/features/mailbox/types";

export type SearchMode = "lexical" | "semantic" | "hybrid";
export type SearchSort = "relevance" | "newest" | "oldest" | "verdict";

export interface SearchParams {
  q: string;
  mode?: SearchMode;
  sort?: SearchSort;
  account?: string;
  limit?: number;
  offset?: number;
  scope?: "threads" | "messages" | "attachments" | "triage";
  verdict?: "ACTION" | "FYI" | "ROUTINE";
}

export type SearchGroupBy = "from" | "list" | "category";

export interface SearchResponse {
  scope: string;
  sort: string;
  mode: SearchMode | string;
  total: number;
  has_more: boolean;
  next_offset?: number | null;
  groups: MailboxResponse["mailbox"]["groups"];
  explain?: unknown;
  degraded?: SearchDegraded | null;
  llm_calls?: number | null;
  prompt_version?: string | null;
}

export interface SearchAggregationRow {
  key: string;
  label: string;
  count: number;
  unread: number;
  oldest?: number | null;
  newest?: number | null;
}

export interface SearchAggregationResponse {
  query: string;
  group_by: SearchGroupBy | string;
  total: number;
  groups: SearchAggregationRow[];
}

export type SavedSearch = components["schemas"]["SavedSearch"];

export function searchKey(params: SearchParams) {
  return ["search", params] as const;
}

export function searchGroupsKey(params: SearchParams & { groupBy: SearchGroupBy }) {
  return ["search-groups", params] as const;
}

export function fetchSearch(
  params: SearchParams,
  opts: { signal?: AbortSignal } = {},
): Promise<SearchResponse> {
  const query = {
    q: params.q,
    mode: params.mode ?? "lexical",
    sort: params.sort === "relevance" ? "relevant" : params.sort,
    limit: params.limit,
    offset: params.offset ?? 0,
    verdict: params.verdict,
    account: params.account || undefined,
  };
  if (params.scope === "triage")
    return mxr().get("/api/v1/mail/triage", {
      params: { query },
      signal: opts.signal,
    });
  return mxr().get("/api/v1/mail/search", {
    params: { query: { ...query, scope: params.scope ?? "threads" } },
    signal: opts.signal,
  });
}

export function fetchSearchGroups(
  params: SearchParams & { groupBy: SearchGroupBy },
  opts: { signal?: AbortSignal } = {},
): Promise<SearchAggregationResponse> {
  return mxr().get("/api/v1/mail/search/groups", {
    params: {
      query: {
        q: params.q,
        mode: params.mode ?? "lexical",
        group_by: params.groupBy,
        limit: params.limit ?? 50,
        account: params.account || undefined,
      },
    },
    signal: opts.signal,
  });
}

export function fetchSavedSearchUnreadCounts(): Promise<{
  counts: Record<string, number>;
}> {
  return mxr().get("/api/v1/platform/saved-searches/unread-counts");
}

export function fetchSavedSearches(): Promise<{ searches: SavedSearch[] }> {
  return mxr().get("/api/v1/platform/saved-searches");
}

export function createSavedSearch(input: { name: string; query: string; mode: SearchMode }) {
  return mxr().post("/api/v1/platform/saved-searches/create", {
    body: { name: input.name, query: input.query, search_mode: input.mode },
  });
}

export function deleteSavedSearch(name: string) {
  return mxr().post("/api/v1/platform/saved-searches/delete", {
    body: { name },
  });
}

export interface SavedSearchPatch {
  new_name?: string;
  query?: string;
  search_mode?: SearchMode;
  sort?: SavedSearch["sort"];
  icon?: string;
  position?: number;
}

export function updateSavedSearch(name: string, patch: SavedSearchPatch) {
  return mxr().post("/api/v1/platform/saved-searches/update", {
    body: { name, ...patch },
  });
}
