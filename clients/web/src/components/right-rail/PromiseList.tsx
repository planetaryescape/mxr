import { Check } from "lucide-react";

import { RuledList, RuledRow } from "@/components/PageParts";
import { Button } from "@/components/ui/button";
import { formatDay } from "@/lib/format";

import type { Commitment } from "./railPayloads";

export function PromiseList({
  promises,
  theirName,
  busy,
  onDone,
}: {
  promises: readonly Commitment[];
  theirName?: string;
  busy: boolean;
  onDone: (id: string) => void;
}) {
  return (
    <RuledList label="Promises" className="-mx-3">
      {promises.map((promise) => (
        <RuledRow
          key={promise.id}
          title={<span className="whitespace-normal break-words">{promise.what}</span>}
          meta={<span className="whitespace-normal">{promiseLine(promise, theirName)}</span>}
          actions={
            <Button
              type="button"
              variant="ghost"
              size="sm"
              disabled={busy}
              aria-label={`Done: ${promise.what}`}
              onClick={() => onDone(promise.id)}
            >
              <Check className="size-3.5" aria-hidden />
              Done
            </Button>
          }
        />
      ))}
    </RuledList>
  );
}

export function promiseLine(promise: Commitment, theirName?: string, now = new Date()): string {
  const mine = promise.direction === "yours";
  const who = mine ? "You promised" : `${theirName || promise.who_owes} promised`;
  const to = mine && !theirName && promise.email ? ` ${promise.email}` : "";
  const due = promise.by_when ? `, due ${formatDay(promise.by_when, now)}` : "";
  return `${who}${to}${due}${due && promise.date_unverified ? " (date unverified)" : ""}`;
}
