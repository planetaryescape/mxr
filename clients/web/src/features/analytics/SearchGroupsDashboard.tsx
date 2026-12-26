import { useQuery } from "@tanstack/react-query";
import { useState, type FormEvent } from "react";

import { BarList, Segmented, searchValue, useDrillToSearch } from "./analyticsParts";
import { PageSection } from "@/components/Page";
import { PageEmpty, PageError, PageNote, PageSkeleton } from "@/components/PageParts";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { fetchSearchGroups, searchGroupsKey, type SearchGroupBy } from "@/features/search/api";
import { plural } from "@/lib/format";
import { useUiPrefs } from "@/state/uiPrefsStore";
import { useHeldPending } from "@/hooks/useDelayedPending";

const GROUPS: { id: SearchGroupBy; label: string }[] = [
  { id: "from", label: "Sender" },
  { id: "list", label: "List" },
  { id: "category", label: "Category" },
];

function drillQuery(query: string, groupBy: SearchGroupBy, key: string): string {
  return `${query} ${groupBy}:${searchValue(key)}`.trim();
}

export function SearchGroupsDashboard() {
  const drill = useDrillToSearch();
  const account = useUiPrefs((state) => state.accountScope) ?? undefined;
  const [draft, setDraft] = useState("is:unread");
  const [query, setQuery] = useState("is:unread");
  const [groupBy, setGroupBy] = useState<SearchGroupBy>("from");
  const params = { q: query, groupBy, account, limit: 50 };
  const groups = useQuery({
    queryKey: searchGroupsKey(params),
    queryFn: ({ signal }) => fetchSearchGroups(params, { signal }),
    enabled: query.trim().length > 0,
  });
  const groupsHeld = useHeldPending(groups.isPending);

  const submit = (event: FormEvent) => {
    event.preventDefault();
    setQuery(draft.trim());
  };

  const rows = groups.data?.groups ?? [];
  return (
    <PageSection
      title="Results"
      description={
        groups.data
          ? `${plural(groups.data.total, "email")} in ${plural(rows.length, "group")}`
          : undefined
      }
      actions={
        <Segmented
          value={groupBy}
          options={GROUPS}
          onChange={setGroupBy}
          label="Group results by"
        />
      }
    >
      <form onSubmit={submit} className="mb-3 flex max-w-xl gap-2">
        <Input
          aria-label="Search to group"
          value={draft}
          onChange={(event) => setDraft(event.target.value)}
          placeholder="older_than:1y has:attachment"
          className="h-8 flex-1 text-sm"
        />
        <Button type="submit" variant="outline" size="sm" disabled={!draft.trim()}>
          Search
        </Button>
      </form>
      <PageNote>Type any search. Choose a row to see its mail.</PageNote>
      {!query ? (
        <PageEmpty
          title="Nothing to group yet"
          body="Type a search and its results appear here, counted by sender, list or category."
        />
      ) : groups.isPending || groupsHeld ? (
        <PageSkeleton label="Grouping results" />
      ) : groups.isError ? (
        <PageError
          title="Couldn't group that search"
          error={groups.error}
          onRetry={() => void groups.refetch()}
        />
      ) : rows.length === 0 ? (
        <PageEmpty title="No matches" body="Try fewer words." />
      ) : (
        <BarList
          label="Results by group"
          rows={rows.map((row) => ({
            id: row.key,
            label: row.label || row.key,
            value: row.count,
            display: plural(row.count, "email"),
            meta: row.unread > 0 ? `${row.unread} unread` : undefined,
            onSelect: () => drill(drillQuery(query, groupBy, row.key)),
          }))}
        />
      )}
    </PageSection>
  );
}
