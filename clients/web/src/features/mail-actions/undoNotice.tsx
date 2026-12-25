import type { MessageRowView } from "@/features/mailbox/types";

import type { MailTarget } from "./target";

export interface UndoNotice {
  title: string;
  detail?: string;
}

export function asNotice(message: string | UndoNotice): UndoNotice {
  return typeof message === "string" ? { title: message } : message;
}

export function itemName(subject: string | null | undefined, who?: string | null): string {
  return [subject?.trim() || "(no subject)", who?.trim()].filter(Boolean).join(", ");
}

export function rowName(row: MessageRowView): string {
  return itemName(row.subject, row.sender);
}

export function targetName(target: MailTarget): string | undefined {
  return target.conversations === 1 && target.primary ? rowName(target.primary) : undefined;
}

export function UndoDetail({ detail, durationMs }: { detail?: string; durationMs: number }) {
  return (
    <>
      {detail ? <span className="block">{detail}</span> : null}
      <span
        aria-hidden
        data-testid="undo-time-left"
        className="mt-2 block h-0.5 w-full overflow-hidden rounded-sm bg-rule-soft"
      >
        <span
          className="countdown-drain undo-drain block h-full w-full bg-text-3"
          style={{ "--countdown-duration": `${durationMs}ms` } as React.CSSProperties}
        />
      </span>
    </>
  );
}
