import { useQuery, useQueryClient } from "@tanstack/react-query";
import { ChevronLeft, ChevronRight } from "lucide-react";
import { useMemo, useState } from "react";

import { fetchEventCategories, fetchEventCount, fetchEvents, type EventLogEntry } from "./api";
import { LEVELS, LogLine, PanelFilters } from "./logParts";
import { useAccountIdentities } from "@/features/accounts/useAccountIdentities";
import { FilterSelect } from "@/components/FilterSelect";
import { FactList, PageEmpty, PageError, PageSkeleton } from "@/components/PageParts";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { plural } from "@/lib/format";
import { useHeldPending } from "@/hooks/useDelayedPending";

const WINDOWS = {
  hour: 3600,
  day: 86_400,
  week: 7 * 86_400,
  month: 30 * 86_400,
  all: null,
} as const;
type Period = keyof typeof WINDOWS;

const PERIODS: readonly (readonly [Period, string])[] = [
  ["hour", "Last hour"],
  ["day", "Last 24 hours"],
  ["week", "Last 7 days"],
  ["month", "Last 30 days"],
  ["all", "All time"],
];

const PAGE_SIZE = 50;

function eventEntryKey(entry: EventLogEntry): string {
  return [
    entry.timestamp,
    entry.level,
    entry.category,
    entry.account_id ?? "",
    entry.message_id ?? "",
    entry.rule_id ?? "",
    entry.summary,
  ].join("|");
}

export function EventsPanel() {
  const queryClient = useQueryClient();
  const [level, setLevel] = useState("all");
  const [category, setCategory] = useState("all");
  const [search, setSearch] = useState("");
  const [period, setPeriod] = useState<Period>("day");
  const [page, setPage] = useState(0);
  const [expanded, setExpanded] = useState<string | null>(null);

  const baseFilter = useMemo(() => {
    const windowSecs = WINDOWS[period];
    return {
      level: level === "all" ? undefined : level,
      category: category === "all" ? undefined : category,
      since: windowSecs !== null ? Math.floor(Date.now() / 1000) - windowSecs : undefined,
      search: search.trim() || undefined,
    };
  }, [level, category, search, period]);

  const events = useQuery({
    queryKey: [
      "diagnostics",
      "events",
      { ...baseFilter, limit: PAGE_SIZE, offset: page * PAGE_SIZE },
    ],
    queryFn: () =>
      fetchEvents({
        ...baseFilter,
        limit: PAGE_SIZE,
        offset: page * PAGE_SIZE,
      }),
    refetchOnWindowFocus: false,
  });
  const eventsHeld = useHeldPending(events.isPending);

  const count = useQuery({
    queryKey: ["diagnostics", "events", "count", baseFilter],
    queryFn: () => fetchEventCount(baseFilter),
    refetchOnWindowFocus: false,
  });

  const categories = useQuery({
    queryKey: ["diagnostics", "events", "categories"],
    queryFn: fetchEventCategories,
    staleTime: 60_000,
  });

  const entries: EventLogEntry[] = events.data?.entries ?? [];
  const total = count.data?.count ?? 0;
  const totalPages = Math.max(1, Math.ceil(total / PAGE_SIZE));

  const accounts = useAccountIdentities();
  const withAccountName = (entry: EventLogEntry) => {
    const name = entry.account_id ? accounts.accountsById.get(entry.account_id)?.name : undefined;
    return entry.account_id && name
      ? entry.summary.replaceAll(entry.account_id, name)
      : entry.summary;
  };

  function applyFilter(update: () => void) {
    setPage(0);
    update();
  }

  const categoryOptions = [
    ["all", "Every kind"],
    ...(categories.data?.categories ?? []).map((name): [string, string] => [name, name]),
  ] satisfies [string, string][];

  return (
    <section aria-label="Events">
      <PanelFilters
        search={
          <Input
            type="search"
            name="event-search"
            aria-label="Search events"
            value={search}
            onChange={(event) => applyFilter(() => setSearch(event.target.value))}
            placeholder="Search events"
            className="h-8 w-full text-sm sm:w-64"
          />
        }
        onRefresh={() =>
          void queryClient.invalidateQueries({ queryKey: ["diagnostics", "events"] })
        }
        count={plural(total, "event")}
      >
        <FilterSelect
          label="Period"
          value={period}
          options={PERIODS}
          onChange={(next) => applyFilter(() => setPeriod(next))}
        />
        <FilterSelect
          label="Level"
          value={level}
          options={LEVELS}
          onChange={(next) => applyFilter(() => setLevel(next))}
        />
        <FilterSelect
          label="Kind"
          value={category}
          options={categoryOptions}
          onChange={(next) => applyFilter(() => setCategory(next))}
        />
      </PanelFilters>

      {events.isPending || eventsHeld ? <PageSkeleton rows={8} label="Loading events" /> : null}
      {events.isError ? (
        <PageError
          title="Couldn't load the events"
          error={events.error}
          onRetry={() => void events.refetch()}
        />
      ) : null}
      {events.isSuccess && entries.length === 0 ? (
        <PageEmpty
          title="No events match"
          body="Each time mxr checks for mail or changes something, it appears here. Choose a longer period or clear the search."
        />
      ) : null}

      {entries.length > 0 ? (
        <ul className="divide-y divide-rule-soft">
          {entries.map((entry, index) => {
            const key = `${eventEntryKey(entry)}|${page * PAGE_SIZE + index}`;
            const isOpen = expanded === key;
            return (
              <LogLine
                key={key}
                at={new Date(entry.timestamp * 1000)}
                level={entry.level}
                kind={entry.category}
              >
                <button
                  type="button"
                  aria-expanded={isOpen}
                  onClick={() => setExpanded(isOpen ? null : key)}
                  className="w-full break-words rounded-sm text-left text-text-1 outline-none focus-visible:ring-2 focus-visible:ring-signal"
                >
                  {withAccountName(entry)}
                </button>
                {isOpen ? (
                  <FactList
                    columns={1}
                    facts={(
                      [
                        ["Account", entry.account_id],
                        ["Email", entry.message_id],
                        ["Rule", entry.rule_id],
                        ["Details", entry.details],
                      ] as [string, string | null | undefined][]
                    )
                      .filter((fact): fact is [string, string] => Boolean(fact[1]))
                      .map(([name, value]) => [
                        name,
                        <span key={name} className="break-all">
                          {value}
                        </span>,
                      ])}
                  />
                ) : null}
              </LogLine>
            );
          })}
        </ul>
      ) : null}

      {totalPages > 1 ? (
        <div className="mt-4 flex items-center justify-end gap-3">
          <span className="type-meta text-text-2">
            Page {page + 1} of {totalPages}
          </span>
          <Button
            variant="outline"
            size="sm"
            onClick={() => setPage((current) => Math.max(0, current - 1))}
            disabled={page === 0}
          >
            <ChevronLeft className="size-3.5" /> Newer
          </Button>
          <Button
            variant="outline"
            size="sm"
            onClick={() => setPage((current) => Math.min(totalPages - 1, current + 1))}
            disabled={page + 1 >= totalPages}
          >
            Older <ChevronRight className="size-3.5" />
          </Button>
        </div>
      ) : null}
    </section>
  );
}
