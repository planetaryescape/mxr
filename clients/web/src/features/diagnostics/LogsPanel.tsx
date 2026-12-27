import { useQuery, useQueryClient } from "@tanstack/react-query";
import { Pause, Play } from "lucide-react";
import { useMemo, useState } from "react";

import { fetchLogs } from "./api";
import { LEVELS, LogLine, PanelFilters } from "./logParts";
import { FilterSelect } from "@/components/FilterSelect";
import { PageEmpty, PageError, PageSkeleton } from "@/components/PageParts";
import { Button } from "@/components/ui/button";
import { plural } from "@/lib/format";
import { Input } from "@/components/ui/input";
import { useHeldPending } from "@/hooks/useDelayedPending";

const LIMITS: readonly (readonly ["50" | "200" | "500" | "1000", string])[] = [
  ["50", "Last 50 lines"],
  ["200", "Last 200 lines"],
  ["500", "Last 500 lines"],
  ["1000", "Last 1,000 lines"],
];

interface LogRow {
  raw: string;
  timestamp?: string;
  level?: string;
  message?: string;
}

function parseLine(line: string): LogRow {
  if (line.startsWith("{")) {
    try {
      const obj = JSON.parse(line) as Record<string, unknown>;
      const timestamp = typeof obj.timestamp === "string" ? obj.timestamp : undefined;
      const level = typeof obj.level === "string" ? obj.level : undefined;
      const fields = obj.fields as Record<string, unknown> | undefined;
      const fieldMessage =
        fields && typeof fields.message === "string" ? fields.message : undefined;
      const topMessage = typeof obj.message === "string" ? obj.message : undefined;
      return { raw: line, timestamp, level, message: fieldMessage ?? topMessage ?? line };
    } catch {}
  }
  return { raw: line };
}

function logRowKey(row: LogRow): string {
  return [row.timestamp ?? "", row.level ?? "", row.message ?? "", row.raw].join("|");
}

export function LogsPanel() {
  const queryClient = useQueryClient();
  const [level, setLevel] = useState<string>("all");
  const [search, setSearch] = useState("");
  const [limit, setLimit] = useState<(typeof LIMITS)[number][0]>("200");
  const [follow, setFollow] = useState(true);

  const params = useMemo(
    () => ({
      limit: Number(limit),
      level: level === "all" ? undefined : level,
      search: search.trim() || undefined,
    }),
    [limit, level, search],
  );

  const logs = useQuery({
    queryKey: ["diagnostics", "logs", params],
    queryFn: () => fetchLogs(params),
    refetchInterval: follow ? 3_000 : false,
    refetchOnWindowFocus: false,
  });
  const logsHeld = useHeldPending(logs.isPending);

  const rows = useMemo(() => {
    const lines = logs.data?.lines ?? [];
    return lines.map(parseLine);
  }, [logs.data]);

  return (
    <section aria-label="Logs">
      <PanelFilters
        search={
          <Input
            type="search"
            name="log-search"
            aria-label="Search the logs"
            value={search}
            onChange={(event) => setSearch(event.target.value)}
            placeholder="Search the logs"
            className="h-8 w-full text-sm sm:w-64"
          />
        }
        onRefresh={() => void queryClient.invalidateQueries({ queryKey: ["diagnostics", "logs"] })}
        count={`${plural(rows.length, "line")} · ${follow ? "updating" : "not updating"}`}
      >
        <FilterSelect label="Level" value={level} options={LEVELS} onChange={setLevel} />
        <FilterSelect label="Lines" value={limit} options={LIMITS} onChange={setLimit} />
        <Button variant="ghost" size="sm" onClick={() => setFollow((current) => !current)}>
          {follow ? <Pause className="size-3.5" /> : <Play className="size-3.5" />}
          {follow ? "Stop updating" : "Keep updating"}
        </Button>
      </PanelFilters>
      {logs.isPending || logsHeld ? <PageSkeleton rows={8} label="Loading logs" /> : null}
      {logs.isError ? (
        <PageError
          title="Couldn't load the logs"
          error={logs.error}
          onRetry={() => void logs.refetch()}
        />
      ) : null}
      {logs.isSuccess && rows.length === 0 ? (
        <PageEmpty
          title="No lines match"
          body="What mxr writes to its log appears here. Clear the search or choose another level."
        />
      ) : null}
      {rows.length > 0 ? (
        <ul className="divide-y divide-rule-soft">
          {rows.map((row) => (
            <LogLine
              key={logRowKey(row)}
              at={row.timestamp ? new Date(row.timestamp) : null}
              level={row.level}
            >
              <span className="break-words font-mono text-text-1">{row.message ?? row.raw}</span>
            </LogLine>
          ))}
        </ul>
      ) : null}
    </section>
  );
}
