import { useQuery } from "@tanstack/react-query";
import { Newspaper, Receipt, ShieldOff } from "lucide-react";

import { messageKindQuery, type SenderKind } from "./api";
import { alsoHere, KIND_LABELS, whyHere } from "./placeCopy";
import { openMoveSenderForKind } from "./placeVerbs";

const ICONS: Partial<Record<SenderKind, typeof Newspaper>> = {
  reading: Newspaper,
  paper_trail: Receipt,
  screened_out: ShieldOff,
};

export function WhyHereLine({
  messageId,
  senderLabel,
}: {
  messageId: string;
  senderLabel: string;
}) {
  const kind = useQuery(messageKindQuery(messageId));
  const data = kind.data;
  if (!data) return null;
  const also = alsoHere(data.assessment?.also);
  if (data.mail_kind.kind === "people" && !also) return null;
  const Icon = ICONS[data.mail_kind.kind] ?? Receipt;
  return (
    <p
      data-testid="reader-why-here"
      className="flex flex-wrap items-center gap-x-3 gap-y-1 px-5 pt-4 text-xs text-muted-foreground"
    >
      <span className="inline-flex items-center gap-1.5">
        <Icon aria-hidden className="size-3.5 shrink-0" />
        {KIND_LABELS[data.mail_kind.kind]}. {whyHere(data.mail_kind)} {also}
      </span>
      <button
        type="button"
        onClick={() => openMoveSenderForKind(data, senderLabel)}
        className="text-muted-foreground underline decoration-border underline-offset-2 hover:text-foreground"
      >
        Move sender…
      </button>
    </p>
  );
}
