import { useQuery } from "@tanstack/react-query";
import { useState } from "react";

import { fetchStaleThreads, rangeDays, type AnalyticsRange } from "./api";
import { Segmented, useOpenThread } from "./analyticsParts";
import { PageSection } from "@/components/Page";
import {
  PageEmpty,
  PageError,
  PageNote,
  PageSkeleton,
  RuledList,
  RuledRow,
} from "@/components/PageParts";
import { formatWhen, plural } from "@/lib/format";
import { useHeldPending } from "@/hooks/useDelayedPending";

type Perspective = "mine" | "theirs";

const PERSPECTIVES: { id: Perspective; label: string }[] = [
  { id: "mine", label: "On me" },
  { id: "theirs", label: "On them" },
];

export function StaleDashboard({ range }: { range: AnalyticsRange }) {
  const openThread = useOpenThread();
  const [perspective, setPerspective] = useState<Perspective>("mine");
  const stale = useQuery({
    queryKey: ["analytics", "stale", perspective, range],
    queryFn: () => fetchStaleThreads(perspective, 14, rangeDays(range)),
  });
  const staleHeld = useHeldPending(stale.isPending);

  return (
    <PageSection
      title={perspective === "mine" ? "Waiting for you" : "Waiting for them"}
      description={stale.data ? plural(stale.data.rows.length, "conversation") : undefined}
      actions={
        <Segmented
          value={perspective}
          options={PERSPECTIVES}
          onChange={setPerspective}
          label="Who should answer"
        />
      }
    >
      <PageNote>
        {perspective === "mine"
          ? "They wrote last, more than two weeks ago."
          : "You wrote last, more than two weeks ago."}
      </PageNote>
      {stale.isPending || staleHeld ? (
        <PageSkeleton label="Loading conversations" />
      ) : stale.isError ? (
        <PageError
          title="Couldn't load these conversations"
          error={stale.error}
          onRetry={() => void stale.refetch()}
        />
      ) : stale.data.rows.length === 0 ? (
        <PageEmpty
          title="Nobody is waiting"
          body="A conversation appears here after two weeks without an answer."
        />
      ) : (
        <RuledList label="Waiting conversations">
          {stale.data.rows.map((row) => (
            <RuledRow
              key={row.thread_id}
              title={row.latest_subject.trim() || "(no subject)"}
              meta={`${row.counterparty_email} · last ${formatWhen(row.latest_date)}`}
              aside={plural(row.days_stale, "day")}
              onOpen={() => openThread(row.thread_id)}
              openLabel={`Open ${row.latest_subject || "conversation"}`}
            />
          ))}
        </RuledList>
      )}
    </PageSection>
  );
}
