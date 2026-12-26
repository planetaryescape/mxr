import { ListChecks } from "lucide-react";
import { useQuery } from "@tanstack/react-query";

import { fetchJobs, type JobData } from "./api";
import { describeJob, JOB_STATUS } from "./describeJob";
import { Details } from "@/components/Details";
import { Page } from "@/components/Page";
import {
  FactList,
  GoToInbox,
  PageEmpty,
  PageError,
  PageSkeleton,
  RuledList,
} from "@/components/PageParts";
import { formatRelative, plural } from "@/lib/format";
import { cn } from "@/lib/utils";
import { useHeldPending } from "@/hooks/useDelayedPending";

export function JobsRoute() {
  const jobs = useQuery({
    queryKey: ["jobs"],
    queryFn: fetchJobs,
    refetchInterval: (query) =>
      (query.state.data ?? []).some((job) => job.status === "queued" || job.status === "running")
        ? 2_000
        : 15_000,
  });
  const jobsHeld = useHeldPending(jobs.isPending);

  return (
    <Page title="Jobs" description="Large changes to your mail, and how far each one has got.">
      {jobs.isPending || jobsHeld ? (
        <PageSkeleton rows={4} label="Loading jobs" />
      ) : jobs.isError ? (
        <PageError
          title="Couldn't load your jobs"
          error={jobs.error}
          onRetry={() => void jobs.refetch()}
        />
      ) : jobs.data.length === 0 ? (
        <PageEmpty
          icon={ListChecks}
          title="Nothing running"
          body="When you change many emails at once, such as archiving a thousand, the progress appears here."
          action={<GoToInbox />}
        />
      ) : (
        <RuledList label="Jobs" className="divide-y divide-rule-soft">
          {jobs.data.map((job) => (
            <JobRow key={job.job_id} job={job} />
          ))}
        </RuledList>
      )}
    </Page>
  );
}

function JobRow({ job }: { job: JobData }) {
  const { progress } = job;
  const active = job.status === "queued" || job.status === "running";
  const pct = progress.total > 0 ? Math.round((progress.completed / progress.total) * 100) : 0;
  const what = describeJob(job.kind, plural(progress.total, "email"));
  const undoIds = job.undo_ids ?? [];
  return (
    <li className="py-3">
      <div className="flex items-baseline justify-between gap-3">
        <span className="type-body text-text-1">{what}</span>
        <span
          className={cn(
            "type-meta shrink-0",
            job.status === "failed" ? "text-destructive" : "text-text-2",
          )}
        >
          {JOB_STATUS[job.status] ?? job.status}
        </span>
      </div>
      {active ? (
        <div
          role="progressbar"
          aria-label={what}
          aria-valuenow={pct}
          className="mt-2 h-1 overflow-hidden bg-muted"
        >
          <div className="h-full bg-signal" style={{ width: `${pct}%` }} />
        </div>
      ) : null}
      <p className="type-meta mt-1 text-text-2">
        {[
          active
            ? `${progress.completed.toLocaleString()} of ${progress.total.toLocaleString()}`
            : null,
          progress.failed > 0 ? `${progress.failed.toLocaleString()} didn't change` : null,
          progress.skipped > 0 ? `${progress.skipped.toLocaleString()} skipped` : null,
          `started ${formatRelative(new Date(job.started_at))}`,
        ]
          .filter(Boolean)
          .join(" · ")}
      </p>
      <Details className="mt-1">
        <FactList
          columns={1}
          facts={[
            ["Job", job.job_id],
            ["Kind", job.kind],
            ...(undoIds.length > 0 ? [["Undo", undoIds.join(", ")] as [string, string]] : []),
            ...(job.error ? [["Error", job.error] as [string, string]] : []),
          ]}
        />
      </Details>
    </li>
  );
}
