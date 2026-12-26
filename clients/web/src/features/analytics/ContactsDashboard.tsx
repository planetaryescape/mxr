import { useQuery } from "@tanstack/react-query";
import { useState } from "react";

import { fetchContactAsymmetry, fetchContactDecay } from "./api";
import { useDrillToSearch } from "./analyticsParts";
import { PageSection } from "@/components/Page";
import { PageEmpty, PageError, PageSkeleton, RuledList, RuledRow } from "@/components/PageParts";
import { Input } from "@/components/ui/input";
import { formatWhen, plural } from "@/lib/format";
import { useHeldPending } from "@/hooks/useDelayedPending";

export function ContactsDashboard() {
  const drill = useDrillToSearch();
  const [thresholdDays, setThresholdDays] = useState(30);
  const asymmetry = useQuery({
    queryKey: ["analytics", "contacts", "asymmetry"],
    queryFn: () => fetchContactAsymmetry(),
  });
  const asymmetryHeld = useHeldPending(asymmetry.isPending);
  const decay = useQuery({
    queryKey: ["analytics", "contacts", "decay", thresholdDays],
    queryFn: () => fetchContactDecay(40, thresholdDays),
  });
  const decayHeld = useHeldPending(decay.isPending);

  return (
    <div className="grid grid-cols-[minmax(0,1fr)] gap-x-10 lg:grid-cols-2">
      <PageSection title="One-sided" description="One of you writes far more than the other.">
        {asymmetry.isPending || asymmetryHeld ? (
          <PageSkeleton label="Loading people" />
        ) : asymmetry.isError ? (
          <PageError
            title="Couldn't load these people"
            error={asymmetry.error}
            onRetry={() => void asymmetry.refetch()}
          />
        ) : asymmetry.data.rows.length === 0 ? (
          <PageEmpty
            title="Nobody yet"
            body="People appear here after you have written to each other a few times."
          />
        ) : (
          <RuledList label="One-sided contacts">
            {asymmetry.data.rows.map((row) => (
              <RuledRow
                key={row.email}
                title={row.display_name || row.email}
                meta={`${row.email} · ${row.total_inbound.toLocaleString()} from them, ${row.total_outbound.toLocaleString()} from you`}
                onOpen={() => drill(`from:${row.email}`)}
                openLabel={`Search mail from ${row.email}`}
              />
            ))}
          </RuledList>
        )}
      </PageSection>
      <PageSection
        title="Gone quiet"
        description={`Nothing from them for ${plural(thresholdDays, "day")} or more.`}
        actions={
          <label className="flex items-center gap-2 type-meta text-text-2">
            <Input
              aria-label="Quiet for at least, in days"
              type="number"
              min={1}
              value={thresholdDays}
              onChange={(event) => setThresholdDays(Math.max(1, Number(event.target.value) || 1))}
              className="h-8 w-16 text-sm"
            />
            days
          </label>
        }
      >
        {decay.isPending || decayHeld ? (
          <PageSkeleton label="Loading people who have gone quiet" />
        ) : decay.isError ? (
          <PageError
            title="Couldn't load these people"
            error={decay.error}
            onRetry={() => void decay.refetch()}
          />
        ) : decay.data.rows.length === 0 ? (
          <PageEmpty
            title="Nobody has gone quiet"
            body="People appear here when they stop writing. Choose fewer days to see them sooner."
          />
        ) : (
          <RuledList label="Quiet contacts">
            {decay.data.rows.map((row) => (
              <RuledRow
                key={row.email}
                title={row.display_name || row.email}
                meta={`${row.email} · last heard ${formatWhen(row.last_inbound_at)}`}
                aside={plural(row.days_since_inbound, "day")}
                onOpen={() => drill(`from:${row.email}`)}
                openLabel={`Search mail from ${row.email}`}
              />
            ))}
          </RuledList>
        )}
      </PageSection>
    </div>
  );
}
