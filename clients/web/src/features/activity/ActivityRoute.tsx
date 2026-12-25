import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Pause, Play, RefreshCw, Undo2 } from "lucide-react";
import { useMemo, useState } from "react";
import { toast } from "sonner";

import {
  fetchActivityCount,
  fetchActivityList,
  pauseActivity,
  redactActivity,
  resumeActivity,
  type ActivityEntry,
  type ActivityTier,
  type ClientKind,
} from "./api";
import {
  describeAction,
  describeContext,
  describeSource,
  isRecordingPaused,
  SOURCE_NAMES,
} from "./describeAction";
import { Details } from "@/components/Details";
import { FilterSelect } from "@/components/FilterSelect";
import { SectionHeading } from "@/components/SectionHeading";
import { Page } from "@/components/Page";
import { PageEmpty, PageError, PageSkeleton } from "@/components/PageParts";
import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from "@/components/ui/alert-dialog";
import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import { Input } from "@/components/ui/input";
import { invalidateMailQueries } from "@/features/mail-actions/mailQueryInvalidation";
import { undoHistoryMutation } from "@/features/mailbox/api";
import { formatDay, formatTime, plural } from "@/lib/format";
import { useHeldPending } from "@/hooks/useDelayedPending";

const WINDOWS = {
  hour: 3_600_000,
  day: 86_400_000,
  week: 7 * 86_400_000,
  month: 30 * 86_400_000,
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

const SOURCES: readonly (readonly [ClientKind | "any", string])[] = [
  ["any", "From anywhere"],
  ...(Object.entries(SOURCE_NAMES) as [ClientKind, string][]),
];

const TIERS: readonly (readonly [ActivityTier | "any", string])[] = [
  ["any", "Any importance"],
  ["important", "Important"],
  ["standard", "Normal"],
  ["ephemeral", "Minor"],
];

interface ActivityBrowserProps {
  embedded?: boolean;
}

function toggle<T>(set: Set<T>, item: T): Set<T> {
  const next = new Set(set);
  if (next.has(item)) next.delete(item);
  else next.add(item);
  return next;
}

export function ActivityBrowser({ embedded = false }: ActivityBrowserProps) {
  const queryClient = useQueryClient();
  const [period, setPeriod] = useState<Period>("day");
  const [source, setSource] = useState<ClientKind | "any">("any");
  const [tier, setTier] = useState<ActivityTier | "any">("any");
  const [technical, setTechnical] = useState(false);
  const [prefix, setPrefix] = useState<string>("");
  const [query, setQuery] = useState<string>("");
  const [includeRedacted, setIncludeRedacted] = useState(false);
  const [selectedIds, setSelectedIds] = useState<Set<number>>(new Set());
  const [confirmRedact, setConfirmRedact] = useState(false);

  const filterParams = useMemo(() => {
    const windowMs = WINDOWS[period];
    return {
      since: windowMs !== null ? Date.now() - windowMs : undefined,
      source: source === "any" ? undefined : [source],
      tier: tier === "any" ? undefined : [tier],
      prefix: prefix.trim() || undefined,
      query: query.trim() || undefined,
      include_redacted: includeRedacted || undefined,
      limit: 200,
    };
  }, [period, source, tier, prefix, query, includeRedacted]);

  const list = useQuery({
    queryKey: ["activity", "list", filterParams],
    queryFn: () => fetchActivityList(filterParams),
    refetchOnWindowFocus: false,
  });
  const listHeld = useHeldPending(list.isPending);
  const count = useQuery({
    queryKey: ["activity", "count", filterParams],
    queryFn: () => fetchActivityCount(filterParams),
    refetchOnWindowFocus: false,
  });

  const marker = useQuery({
    queryKey: ["activity", "marker"],
    queryFn: () => fetchActivityList({ action: ["activity.paused", "activity.resumed"], limit: 1 }),
    refetchOnWindowFocus: false,
  });
  const paused = isRecordingPaused(marker.data?.entries[0], Date.now());

  const pauseMut = useMutation({
    mutationFn: () => pauseActivity(null),
    onSuccess: () => {
      toast.success("Activity recording paused");
      void queryClient.invalidateQueries({ queryKey: ["activity"] });
    },
    onError: (error: Error) =>
      toast.error("Couldn't pause recording", { description: error.message }),
  });
  const resumeMut = useMutation({
    mutationFn: () => resumeActivity(),
    onSuccess: () => {
      toast.success("Activity recording resumed");
      void queryClient.invalidateQueries({ queryKey: ["activity"] });
    },
    onError: (error: Error) =>
      toast.error("Couldn't resume recording", { description: error.message }),
  });
  const redactMut = useMutation({
    mutationFn: (ids: number[]) => redactActivity(ids, null, false),
    onSuccess: (data, ids) => {
      toast.success(
        `Erased the details of ${plural(data?.count ?? ids.length, "entry", "entries")}`,
      );
      setSelectedIds(new Set());
      setConfirmRedact(false);
      void queryClient.invalidateQueries({ queryKey: ["activity"] });
    },
    onError: (error: Error) =>
      toast.error("Couldn't erase the details", { description: error.message }),
  });

  const undoMut = useMutation({
    mutationFn: (mutationId: string) => undoHistoryMutation(mutationId),
    onSuccess: () => {
      toast.success("Undone");
      void invalidateMailQueries();
      void queryClient.invalidateQueries({ queryKey: ["activity"] });
    },
    onError: (error: Error) => {
      toast.error("Couldn't undo that", { description: error.message });
      void queryClient.invalidateQueries({ queryKey: ["activity"] });
    },
  });

  const entries: ActivityEntry[] = list.data?.entries ?? [];

  const days = groupByDay(entries);

  const recording = paused ? (
    <div className="mb-4 flex flex-wrap items-center gap-3 border border-rule px-3 py-2">
      <p className="type-body min-w-0 flex-1 text-text-1">
        Recording is paused. mxr isn't keeping new activity.
      </p>
      <Button
        variant="outline"
        size="sm"
        onClick={() => resumeMut.mutate()}
        disabled={resumeMut.isPending}
      >
        <Play className="size-3.5" />
        Resume recording
      </Button>
    </div>
  ) : null;

  const filters = (
    <>
      <Input
        type="search"
        name="activity-search"
        aria-label="Search activity"
        value={query}
        onChange={(event) => setQuery(event.target.value)}
        placeholder="Search activity"
        className="h-8 w-full text-sm sm:w-64"
      />
      <FilterSelect label="Period" value={period} options={PERIODS} onChange={setPeriod} />
      <FilterSelect label="Done from" value={source} options={SOURCES} onChange={setSource} />
    </>
  );

  const body = (
    <div>
      {recording}
      {selectedIds.size > 0 ? (
        <div className="mb-2 flex flex-wrap items-center gap-2">
          <span className="type-body mr-auto text-text-1">{selectedIds.size} selected</span>
          <Button size="sm" variant="ghost" onClick={() => setSelectedIds(new Set())}>
            Clear selection
          </Button>
          <Button size="sm" variant="destructive" onClick={() => setConfirmRedact(true)}>
            Erase details
          </Button>
        </div>
      ) : entries.length > 0 ? (
        <div className="mb-4 flex items-center gap-3 px-2">
          <Checkbox
            aria-label="Select all shown entries"
            checked={false}
            onCheckedChange={() => setSelectedIds(new Set(entries.map((entry) => entry.id)))}
          />
          <span className="type-meta text-text-2">
            {count.data
              ? count.data.count > entries.length
                ? `The latest ${entries.length} of ${plural(count.data.count, "entry", "entries")}`
                : plural(count.data.count, "entry", "entries")
              : ""}
          </span>
        </div>
      ) : null}

      {list.isPending || listHeld ? (
        <PageSkeleton rows={8} label="Loading activity" />
      ) : list.isError ? (
        <PageError
          title="Couldn't load your activity"
          error={list.error}
          onRetry={() => void list.refetch()}
        />
      ) : entries.length === 0 ? (
        <PageEmpty
          title="Nothing here for this period"
          body="What you do in mxr appears here: mail you archive, send or search for. Choose a longer period to see more."
          action={
            period === "all" ? undefined : (
              <Button size="sm" variant="outline" onClick={() => setPeriod("all")}>
                Show all time
              </Button>
            )
          }
        />
      ) : (
        days.map((day) => (
          <section key={day.label} aria-label={day.label} className="mb-6">
            <SectionHeading className="mb-1 px-2">{day.label}</SectionHeading>
            <ul>
              {day.entries.map((entry) => (
                <Entry
                  key={entry.id}
                  entry={entry}
                  technical={technical}
                  selected={selectedIds.has(entry.id)}
                  onSelect={() => setSelectedIds(toggle(selectedIds, entry.id))}
                  onUndo={
                    entry.mutation_id
                      ? () => entry.mutation_id && undoMut.mutate(entry.mutation_id)
                      : undefined
                  }
                  undoing={undoMut.isPending}
                />
              ))}
            </ul>
          </section>
        ))
      )}

      <Details className="mt-6" onOpenChange={setTechnical}>
        <p className="type-meta mb-3 max-w-[65ch] text-text-2">
          While this is open, each entry also shows its internal name and what it recorded.
        </p>
        <div className="flex flex-wrap items-center gap-x-3 gap-y-2">
          <FilterSelect label="Importance" value={tier} options={TIERS} onChange={setTier} />
          <Input
            name="activity-prefix"
            aria-label="Internal name starts with"
            value={prefix}
            onChange={(event) => setPrefix(event.target.value)}
            placeholder="Internal name, such as mail."
            className="h-8 w-full text-sm sm:w-64"
          />
          <label className="type-body flex min-h-8 items-center gap-2 text-text-1 pointer-coarse:min-h-11">
            <Checkbox
              checked={includeRedacted}
              onCheckedChange={(checked) => setIncludeRedacted(checked === true)}
            />
            Show erased entries
          </label>
        </div>
      </Details>

      <AlertDialog open={confirmRedact} onOpenChange={setConfirmRedact}>
        <AlertDialogContent>
          <AlertDialogHeader>
            <AlertDialogTitle>
              Erase the details of {plural(selectedIds.size, "entry", "entries")}?
            </AlertDialogTitle>
            <AlertDialogDescription>
              The entries stay in the list, but what they recorded is gone. You can't undo this.
            </AlertDialogDescription>
          </AlertDialogHeader>
          <AlertDialogFooter>
            <AlertDialogCancel disabled={redactMut.isPending}>Cancel</AlertDialogCancel>
            <AlertDialogAction
              variant="destructive"
              disabled={redactMut.isPending}
              onClick={(event) => {
                event.preventDefault();
                redactMut.mutate(Array.from(selectedIds));
              }}
            >
              Erase details
            </AlertDialogAction>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
    </div>
  );

  const refresh = () => void queryClient.invalidateQueries({ queryKey: ["activity"] });
  const actions = [
    { label: "Refresh", icon: RefreshCw, onSelect: refresh },
    ...(paused
      ? []
      : [
          {
            label: "Pause recording",
            icon: Pause,
            onSelect: () => pauseMut.mutate(),
            disabled: pauseMut.isPending || marker.isPending,
          },
        ]),
  ];

  if (embedded)
    return (
      <div className="mx-auto max-w-[72rem]">
        <div className="mb-4 flex flex-wrap items-center gap-2">
          {filters}
          <Button variant="ghost" size="sm" onClick={refresh}>
            <RefreshCw className="size-3.5" />
            Refresh
          </Button>
        </div>
        {body}
      </div>
    );
  return (
    <Page
      title="Activity"
      description="What you did in mxr. This record stays on this computer."
      toolbar={filters}
      overflow={actions}
    >
      {body}
    </Page>
  );
}

export function ActivityRoute() {
  return <ActivityBrowser />;
}

function groupByDay(entries: readonly ActivityEntry[]) {
  const days: { label: string; entries: ActivityEntry[] }[] = [];
  for (const entry of entries) {
    const label = formatDay(new Date(entry.ts));
    const last = days.at(-1);
    if (last?.label === label) last.entries.push(entry);
    else days.push({ label, entries: [entry] });
  }
  return days;
}

function Entry({
  entry,
  technical,
  selected,
  onSelect,
  onUndo,
  undoing,
}: {
  entry: ActivityEntry;
  technical: boolean;
  selected: boolean;
  onSelect: () => void;
  onUndo?: () => void;
  undoing: boolean;
}) {
  const what = describeAction(entry.action);
  const time = formatTime(new Date(entry.ts));
  const about = entry.redacted ? "Details erased" : (entry.about ?? describeContext(entry.context));
  return (
    <li className="flex items-start gap-3 rounded-lg px-2 py-2 hover:bg-ink-lamp">
      <Checkbox
        className="mt-0.5"
        aria-label={`Select ${what}, ${time}`}
        checked={selected}
        onCheckedChange={onSelect}
      />
      <div className="min-w-0 flex-1">
        <p className="type-body break-words text-text-1">
          {what}
          {about ? <span className="text-text-2"> · {about}</span> : null}
        </p>
        {technical ? (
          <p className="type-meta break-all text-text-2">
            {[
              entry.action,
              entry.target_kind && entry.target_id
                ? `${entry.target_kind}:${entry.target_id}`
                : entry.target_kind,
              entry.tier,
              entry.context && !entry.redacted ? JSON.stringify(entry.context) : null,
            ]
              .filter(Boolean)
              .join(" · ")}
          </p>
        ) : null}
      </div>
      {onUndo ? (
        <Button type="button" variant="outline" size="sm" disabled={undoing} onClick={onUndo}>
          <Undo2 className="size-3.5" />
          Undo
        </Button>
      ) : null}
      <span className="type-meta hidden shrink-0 text-text-2 sm:block">
        {describeSource(entry.source)}
      </span>
      <time className="type-meta w-16 shrink-0 text-right tabular-nums text-text-2">{time}</time>
    </li>
  );
}
