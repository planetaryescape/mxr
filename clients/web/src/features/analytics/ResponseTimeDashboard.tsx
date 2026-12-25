import { useQuery } from "@tanstack/react-query";
import { useState } from "react";

import { fetchResponseTime, rangeDays, type AnalyticsRange, type ResponseDirection } from "./api";
import { BarList, Segmented, formatDuration, NO_FIGURE } from "./analyticsParts";
import { PageSection } from "@/components/Page";
import { FactList, PageEmpty, PageError, PageNote, PageSkeleton } from "@/components/PageParts";
import { plural } from "@/lib/format";
import { SectionHeading } from "@/components/SectionHeading";
import { useHeldPending } from "@/hooks/useDelayedPending";

const DIRECTIONS: { id: ResponseDirection; label: string }[] = [
  { id: "they_replied", label: "Theirs" },
  { id: "i_replied", label: "Mine" },
];

const OPEN_ENDED = 4_294_967_295;

function bucketLabel(upper: number, previous: number | null): string {
  if (upper >= OPEN_ENDED) return `${formatDuration(previous ?? 0)} or more`;
  return `under ${formatDuration(upper)}`;
}

export function ResponseTimeDashboard({ range }: { range: AnalyticsRange }) {
  const [direction, setDirection] = useState<ResponseDirection>("they_replied");
  const response = useQuery({
    queryKey: ["analytics", "response", range, direction],
    queryFn: () => fetchResponseTime(rangeDays(range), direction),
  });
  const responseHeld = useHeldPending(response.isPending);
  const summary = response.data?.summary;
  const histogram = summary?.histogram ?? [];

  return (
    <PageSection
      title={direction === "they_replied" ? "Their replies" : "Your replies"}
      actions={
        <Segmented
          value={direction}
          options={DIRECTIONS}
          onChange={setDirection}
          label="Whose replies"
        />
      }
    >
      <PageNote>
        {direction === "they_replied"
          ? "How long others take to answer mail you sent."
          : "How long you take to answer mail you received."}
      </PageNote>
      {response.isPending || responseHeld ? (
        <PageSkeleton rows={4} label="Loading reply times" />
      ) : response.isError ? (
        <PageError
          title="Couldn't load reply times"
          error={response.error}
          onRetry={() => void response.refetch()}
        />
      ) : !summary || summary.sample_count === 0 ? (
        <PageEmpty
          title="No replies in this period"
          body="Reply times appear here once there are answers to measure. Choose a longer period to see more."
        />
      ) : (
        <div className="grid max-w-4xl grid-cols-[minmax(0,1fr)] gap-8">
          <FactList
            facts={[
              ["Half come within", formatDuration(summary.clock_p50_seconds)],
              ["Nine in ten come within", formatDuration(summary.clock_p90_seconds)],
              ["Half, in working hours", businessHours(summary.business_hours_p50_seconds)],
              ["Nine in ten, in working hours", businessHours(summary.business_hours_p90_seconds)],
              ["Counted", plural(summary.sample_count, "reply", "replies")],
            ]}
          />
          {histogram.length > 0 ? (
            <div>
              <SectionHeading as="h3" className="mb-2">
                How long they took
              </SectionHeading>
              <BarList
                label="Replies by time taken"
                rows={histogram.map((bucket, index) => ({
                  id: String(bucket.upper_bound_seconds),
                  label: bucketLabel(
                    bucket.upper_bound_seconds,
                    histogram[index - 1]?.upper_bound_seconds ?? null,
                  ),
                  value: bucket.count,
                  display: plural(bucket.count, "reply", "replies"),
                }))}
              />
            </div>
          ) : null}
        </div>
      )}
    </PageSection>
  );
}

function businessHours(seconds: number | null | undefined): string {
  return seconds ? formatDuration(seconds) : NO_FIGURE;
}
