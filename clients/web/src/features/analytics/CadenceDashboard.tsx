import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useState, type FormEvent } from "react";
import { toast } from "sonner";

import { fetchCadenceDrift, fetchCadenceWatchlist, unwatchCadence, watchCadence } from "./api";
import { formatDays, useDrillToSearch } from "./analyticsParts";
import { PageSection } from "@/components/Page";
import {
  PageEmpty,
  PageError,
  PageNote,
  PageSkeleton,
  RuledList,
  RuledRow,
} from "@/components/PageParts";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { formatWhen, formatRelative } from "@/lib/format";
import { useUiPrefs } from "@/state/uiPrefsStore";
import { useHeldPending } from "@/hooks/useDelayedPending";

export function CadenceDashboard() {
  const qc = useQueryClient();
  const drill = useDrillToSearch();
  const accountId = useUiPrefs((state) => state.accountScope);
  const [email, setEmail] = useState("");
  const [expected, setExpected] = useState("");
  const drift = useQuery({
    queryKey: ["analytics", "cadence-drift", accountId],
    queryFn: () => fetchCadenceDrift(accountId),
  });
  const driftHeld = useHeldPending(drift.isPending);
  const watchlist = useQuery({
    queryKey: ["analytics", "cadence-watch", accountId],
    queryFn: () => fetchCadenceWatchlist(accountId),
  });
  const watchlistHeld = useHeldPending(watchlist.isPending);
  const refresh = () => {
    void qc.invalidateQueries({ queryKey: ["analytics", "cadence-drift"] });
    void qc.invalidateQueries({ queryKey: ["analytics", "cadence-watch"] });
  };
  const watch = useMutation({
    mutationFn: () =>
      watchCadence({
        accountId,
        email: email.trim(),
        expectedDays: expected.trim() ? Number(expected) : null,
      }),
    onSuccess: () => {
      toast.success(`Added ${email.trim()}`);
      setEmail("");
      setExpected("");
      refresh();
    },
    onError: (error) => toast.error("Couldn't add that person", { description: error.message }),
  });
  const unwatch = useMutation({
    mutationFn: (target: string) => unwatchCadence({ accountId, email: target }),
    onSuccess: (_result, target) => {
      toast.success(`Removed ${target}`);
      refresh();
    },
    onError: (error) => toast.error("Couldn't remove that person", { description: error.message }),
  });

  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (email.trim()) watch.mutate();
  };

  return (
    <div className="grid grid-cols-[minmax(0,1fr)] gap-x-10 lg:grid-cols-[minmax(0,1fr)_minmax(0,22rem)]">
      <PageSection title="Late" description="Quiet for longer than usual.">
        {drift.isPending || driftHeld ? (
          <PageSkeleton label="Loading people who are late" />
        ) : drift.isError ? (
          <PageError
            title="Couldn't load who is late"
            error={drift.error}
            onRetry={() => void drift.refetch()}
          />
        ) : drift.data.rows.length === 0 ? (
          <PageEmpty
            title="Nobody is late"
            body={
              (watchlist.data?.entries.length ?? 0) === 0
                ? "Add a person to your list. They appear here when they go quiet for longer than usual."
                : "Everybody on your list has written as often as usual."
            }
          />
        ) : (
          <RuledList label="People who are late">
            {drift.data.rows.map((row) => (
              <RuledRow
                key={row.email}
                title={row.display_name || row.email}
                meta={`${row.email} · usually every ${formatDays(row.expected_days)} · last ${row.last_contact_at ? formatWhen(row.last_contact_at) : "never"}`}
                aside={<span className="text-text-1">{formatDays(row.drift_days)} late</span>}
                onOpen={() => drill(`from:${row.email}`)}
                openLabel={`Search mail from ${row.email}`}
              />
            ))}
          </RuledList>
        )}
      </PageSection>
      <PageSection title="Your list">
        <form onSubmit={submit} className="mb-3 flex gap-2">
          <Input
            aria-label="Email address to add"
            type="email"
            value={email}
            onChange={(event) => setEmail(event.target.value)}
            placeholder="person@example.com"
            className="h-8 min-w-0 flex-1 text-sm"
          />
          <Input
            aria-label="Usual days between emails (optional)"
            type="number"
            min={1}
            value={expected}
            onChange={(event) => setExpected(event.target.value)}
            placeholder="days"
            className="h-8 w-20 text-sm"
          />
          <Button
            type="submit"
            variant="outline"
            size="sm"
            disabled={!email.trim() || watch.isPending}
          >
            Add
          </Button>
        </form>
        <PageNote>Leave the days empty and mxr works them out from past mail.</PageNote>
        {watchlist.isPending || watchlistHeld ? (
          <PageSkeleton rows={3} label="Loading your list" />
        ) : watchlist.isError ? (
          <PageError
            title="Couldn't load your list"
            error={watchlist.error}
            onRetry={() => void watchlist.refetch()}
          />
        ) : watchlist.data.entries.length === 0 ? (
          <p className="py-2 type-body text-text-2">The people you add appear here.</p>
        ) : (
          <RuledList label="People on your list">
            {watchlist.data.entries.map((entry) => (
              <RuledRow
                key={entry.email}
                title={entry.email}
                meta={`${entry.expected_days ? `every ${formatDays(entry.expected_days)}` : "as often as usual"} · added ${formatRelative(entry.added_at)}${entry.note ? ` · ${entry.note}` : ""}`}
                actions={
                  <Button
                    variant="ghost"
                    size="sm"
                    disabled={unwatch.isPending}
                    onClick={() => unwatch.mutate(entry.email)}
                    aria-label={`Remove ${entry.email}`}
                  >
                    Remove
                  </Button>
                }
              />
            ))}
          </RuledList>
        )}
      </PageSection>
    </div>
  );
}
