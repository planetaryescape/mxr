import { Link } from "@tanstack/react-router";
import { ChevronRight, CircleHelp } from "lucide-react";
import { useState } from "react";

import { Popover, PopoverContent, PopoverTrigger } from "@/components/ui/popover";
import { plural } from "@/lib/format";

import { useArrivalsQuery } from "./api";
import { countLink, lineParts, linkedCounts, shownLine, sinceLine } from "./arrivalLine";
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
  const [open, setOpen] = useState(false);
  const questions = arrivals.not_sure ?? [];
  const waiting = Math.max(questions.length, arrivals.not_sure_pending_total ?? 0);
  const provisional = arrivals.classification_report?.fallback ?? 0;
  return (
    <section aria-label="New mail" data-testid="arrivals" className="mx-5 mt-5">
      <button
        type="button"
        aria-expanded={open}
        data-testid="arrivals-summary"
        onClick={() => setOpen(!open)}
        className="type-eyebrow inline-flex min-h-7 pointer-coarse:min-h-11 items-center gap-1.5 text-left text-text-2 hover:text-text-1"
      >
        {waiting > 0
          ? `Help sort ${waiting} ${waiting === 1 ? "email" : "emails"}`
          : arrivals.total > 0
            ? `${plural(arrivals.total, "new email")} ${sinceLine(arrivals)}`
            : "New mail"}
        <ChevronRight aria-hidden className={open ? "size-3.5 rotate-90" : "size-3.5"} />
      </button>
      {open ? (
        <div className="grid gap-3 pt-1">
          <NotSureSection questions={questions} hint={arrivals.not_sure_hint ?? undefined} />
          <div className="grid gap-1">
            <ArrivalsLine arrivals={arrivals} nowWaiting={nowWaiting} />
            {arrivals.track_record ? (
              <p data-testid="arrivals-track-record" className="type-meta text-text-2">
                {arrivals.track_record}
              </p>
            ) : null}
            {provisional > 0 ? (
              <p data-testid="classification-report" className="type-meta text-text-2">
                {plural(provisional, "email")} may move once mxr has read more of{" "}
                {provisional === 1 ? "it" : "them"}.
              </p>
            ) : null}
          </div>
        </div>
      ) : null}
    </section>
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
      className="flex flex-wrap items-baseline gap-x-1 type-meta text-text-2"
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
        <PopoverContent align="start" data-testid="arrivals-never-bury" className="type-body">
          {arrivals.never_bury}
        </PopoverContent>
      </Popover>
    </p>
  );
}
