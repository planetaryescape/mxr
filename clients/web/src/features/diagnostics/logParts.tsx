import { RefreshCw } from "lucide-react";
import type { ReactNode } from "react";

import { Button } from "@/components/ui/button";
import { formatDayTime } from "@/lib/format";
import { cn } from "@/lib/utils";

export const LEVELS: readonly (readonly [string, string])[] = [
  ["all", "Every level"],
  ["error", "Errors"],
  ["warn", "Warnings"],
  ["info", "Information"],
  ["debug", "Debug"],
  ["trace", "Trace"],
];

const LEVEL_WORDS: Record<string, string> = {
  error: "Error",
  warn: "Warning",
  info: "Info",
  debug: "Debug",
  trace: "Trace",
};

export function PanelFilters({
  search,
  children,
  onRefresh,
  count,
}: {
  search: ReactNode;
  children: ReactNode;
  onRefresh: () => void;
  count: string;
}) {
  return (
    <>
      <div className="flex flex-wrap items-center gap-2">
        {search}
        {children}
        <Button variant="ghost" size="sm" onClick={onRefresh}>
          <RefreshCw className="size-3.5" />
          Refresh
        </Button>
      </div>
      <p className="type-meta mb-3 mt-2 text-text-2">{count}</p>
    </>
  );
}

export function LogLine({
  at,
  level,
  kind,
  children,
}: {
  at: Date | null;
  level?: string;
  kind?: string;
  children: ReactNode;
}) {
  const low = level?.toLowerCase() ?? "";
  return (
    <li className="type-meta grid gap-x-4 gap-y-0.5 py-1.5 sm:grid-cols-[11rem_minmax(0,1fr)]">
      <span className="flex flex-wrap gap-x-2 text-text-2 sm:block">
        <time className="tabular-nums">{formatDayTime(at)}</time>
        <span className="block">
          {low ? (
            <span
              className={cn(low === "error" && "text-destructive", low === "warn" && "text-cue")}
            >
              {LEVEL_WORDS[low] ?? level}
            </span>
          ) : null}
          {kind ? ` · ${kind}` : null}
        </span>
      </span>
      <div className="min-w-0">{children}</div>
    </li>
  );
}
