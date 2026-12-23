import { Link } from "@tanstack/react-router";
import { ChevronRight, CircleHelp } from "lucide-react";

import { Popover, PopoverContent, PopoverTrigger } from "@/components/ui/popover";

import { useArrivalsQuery } from "./api";
import { countLink, lineParts, linkedCounts, shownLine } from "./arrivalLine";
import { NotSureSection } from "./NotSureSection";
import type { Arrivals } from "./types";

export function ArrivalsSection({ nowWaiting }: { nowWaiting: boolean }) {
  const arrivals = useArrivalsQuery();
  if (!arrivals.data) return null;
  return <ArrivalsView arrivals={arrivals.data} nowWaiting={nowWaiting} />;
}

export function ArrivalsView({
  arrivals,
  nowWaiting,
}: {
  arrivals: Arrivals;
  nowWaiting: boolean;
}) {
  const notSureCount = Math.max(
    arrivals.not_sure?.length ?? 0,
    arrivals.not_sure_pending_total ?? 0,
  );
  const received = arrivals.counts.filter((count) => count.count > 0).map((count) => count.label);
  return (
    <div className="shrink-0 border-b border-rule-soft px-5 py-2">
      <details data-testid="arrivals" className="group/arrivals">
        <summary
          data-testid="arrivals-summary"
          className="type-meta flex cursor-pointer list-none items-start gap-1.5 text-text-3 outline-none marker:hidden focus-visible:ring-2 focus-visible:ring-signal [&::-webkit-details-marker]:hidden"
        >
          <ChevronRight
            aria-hidden
            className="mt-0.5 size-3 shrink-0 group-open/arrivals:rotate-90"
            strokeWidth={1.75}
          />
          <span className="min-w-0">
            {arrivals.total > 0
              ? [`Since ${arrivals.since_label}: ${arrivals.total} arrived`, ...received].join(
                  " · ",
                )
              : arrivals.line}
            {notSureCount > 0 ? (
              <span className="text-cue">
                {` · ${notSureCount} ${notSureCount === 1 ? "email needs" : "emails need"} sorting`}
              </span>
            ) : null}
          </span>
        </summary>
        <div className="space-y-1 pb-1 pt-2">
          <ArrivalsLine arrivals={arrivals} nowWaiting={nowWaiting} />
          {arrivals.track_record ? (
            <p data-testid="arrivals-track-record" className="text-xs text-muted-foreground">
              {arrivals.track_record}
            </p>
          ) : null}
          {arrivals.classification_report && arrivals.classification_report.fallback > 0 ? (
            <div className="type-meta text-text-3" data-testid="classification-report">
              <p>
                {arrivals.classification_report.fallback} emails placed provisionally
                {arrivals.classification_report.truncated ? " in this sample" : ""}.
              </p>
              {arrivals.classification_report.pending_body > 0 ? (
                <p>{arrivals.classification_report.pending_body} need more of the email.</p>
              ) : null}
            </div>
          ) : null}
        </div>
      </details>
      <NotSureSection
        questions={arrivals.not_sure ?? []}
        heading={arrivals.not_sure_line ?? undefined}
        hint={arrivals.not_sure_hint ?? undefined}
      />
    </div>
  );
}

export function ArrivalsLine({
  arrivals,
  nowWaiting,
}: {
  arrivals: Arrivals;
  nowWaiting: boolean;
}) {
  const line = shownLine(arrivals, nowWaiting);
  const parts = lineParts(line, linkedCounts(arrivals));
  return (
    <p
      data-testid="arrivals-line"
      className="flex flex-wrap items-baseline gap-x-1 text-xs text-muted-foreground"
    >
      <span>
        {parts.map((part) =>
          "text" in part ? (
            <span key={part.at}>{part.text}</span>
          ) : (
            <Link
              key={part.at}
              to="/arrivals"
              search={countLink(arrivals, part.count)}
              data-testid={`arrivals-count-${part.count.bucket}`}
              className="underline decoration-border underline-offset-2 hover:text-foreground hover:decoration-current"
            >
              {part.count.label}
            </Link>
          ),
        )}
      </span>
      <Link
        to="/arrivals"
        search={{ view: "corrections" }}
        data-testid="arrivals-corrections-link"
        className="ml-1 underline decoration-border underline-offset-2 hover:text-foreground hover:decoration-current"
      >
        What you taught
      </Link>
      <Popover>
        <PopoverTrigger
          aria-label="Which mail is never sorted away"
          className="inline-flex size-6 items-center justify-center self-center rounded-sm hover:text-foreground"
        >
          <CircleHelp className="size-3.5" />
        </PopoverTrigger>
        <PopoverContent
          align="start"
          data-testid="arrivals-never-bury"
          className="text-xs leading-snug"
        >
          {arrivals.never_bury}
        </PopoverContent>
      </Popover>
    </p>
  );
}
