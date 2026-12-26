import { useQuery } from "@tanstack/react-query";
import { Bell, MessagesSquare, Newspaper, ShieldOff, type LucideIcon } from "lucide-react";

import { openMovePicker } from "@/features/arrivals/moves";
import type { ModeId } from "@/features/arrivals/types";

import { messageKindQuery, type SenderKind } from "./api";
import { alsoHere, KIND_LABELS, whyHere } from "./placeCopy";
import { openMoveSenderForKind } from "./placeVerbs";

const ICONS: Record<SenderKind, LucideIcon> = {
  people: MessagesSquare,
  reading: Newspaper,
  paper_trail: Bell,
  screened_out: ShieldOff,
};

const HOME_MODE: Record<string, ModeId> = {
  messages: "messages",
  todo: "todo",
  updates: "updates",
  reading: "reading",
  archive: "archive",
  people: "messages",
  paper_trail: "updates",
};

export function WhyHereLine({
  messageId,
  senderLabel,
  subject,
}: {
  messageId: string;
  senderLabel: string;
  subject?: string;
}) {
  const kind = useQuery(messageKindQuery(messageId));
  const data = kind.data;
  if (!data) return null;
  const assessment = data.assessment ?? null;
  const also = alsoHere(assessment?.also);
  const Icon = ICONS[data.mail_kind.kind] ?? Bell;
  const here = HOME_MODE[assessment?.home ?? data.mail_kind.kind];
  const flags: string[] = [];
  if (data.mail_kind.corrected) flags.push("You chose");
  if (assessment?.not_sure) flags.push("Not sure");
  if (assessment?.fallback) flags.push("May move");
  if (assessment?.pending_body) flags.push("Waiting for full email");
  const hasDetails = Boolean(
    assessment &&
    (assessment.deciding?.reason || assessment.overridden.length > 0 || assessment.not_sure),
  );
  return (
    <div
      data-testid="reader-why-here"
      className="type-meta flex flex-col gap-1 px-5 pt-4 text-text-3"
    >
      <div className="flex flex-wrap items-center gap-x-3 gap-y-1">
        <span className="inline-flex flex-wrap items-center gap-1.5">
          <Icon aria-hidden className="size-3.5 shrink-0" strokeWidth={1.75} />
          <span className="text-text-2">{KIND_LABELS[data.mail_kind.kind]}.</span>
          <span>
            {whyHere(data.mail_kind)}
            {also ? ` ${also}` : ""}
            {flags.length > 0 ? " ·" : ""}
          </span>
          {flags.map((flag, at) => (
            <span key={flag} className={flag === "Not sure" ? "text-text-1" : "text-text-2"}>
              {flag}
              {at < flags.length - 1 ? " ·" : ""}
            </span>
          ))}
        </span>
        <span className="inline-flex items-center gap-3">
          <button
            type="button"
            onClick={() =>
              openMovePicker({
                messageId,
                label: subject || senderLabel || "(no subject)",
                senderLabel,
                here,
              })
            }
            className="min-h-6 text-text-2 underline decoration-rule underline-offset-2 hover:text-text-1 pointer-coarse:min-h-11"
          >
            Move email…
          </button>
          <button
            type="button"
            onClick={() => openMoveSenderForKind(data, senderLabel)}
            className="min-h-6 text-text-2 underline decoration-rule underline-offset-2 hover:text-text-1 pointer-coarse:min-h-11"
          >
            Move sender…
          </button>
        </span>
      </div>
      {hasDetails && assessment ? (
        <details className="text-text-3">
          <summary className="cursor-pointer select-none py-1 hover:text-text-2 pointer-coarse:py-3.5">
            Why it is here
          </summary>
          <dl className="mt-1.5 grid grid-cols-[6rem_minmax(0,1fr)] gap-x-3 gap-y-1 border-l border-rule pl-3 text-text-2">
            <dt className="text-text-3">Because</dt>
            <dd>{assessment.deciding.reason || assessment.deciding.rule}</dd>
            {assessment.not_sure ? (
              <>
                <dt className="text-text-3">Not sure</dt>
                <dd className="text-text-1">{assessment.not_sure}</dd>
              </>
            ) : null}
            {assessment.overridden.length > 0 ? (
              <>
                <dt className="text-text-3">It could also be</dt>
                <dd>
                  {assessment.overridden.map((claim) => claim.reason || claim.rule).join(" · ")}
                </dd>
              </>
            ) : null}
          </dl>
        </details>
      ) : null}
    </div>
  );
}
