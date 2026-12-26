import { cn } from "@/lib/utils";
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

export function UndoDetail({ detail, durationMs }: { detail?: string; durationMs?: number }) {
  return (
    <>
      {detail ? <span className="block">{detail}</span> : null}
      <span
        aria-hidden
        data-testid="undo-time-left"
        className="mt-2 block h-0.5 w-full overflow-hidden rounded-sm bg-rule-soft"
      >
        <span
          className={cn(
            "block h-full w-full bg-text-3",
            durationMs && "countdown-drain undo-drain",
          )}
          style={{ "--countdown-duration": `${durationMs ?? 0}ms` } as React.CSSProperties}
        />
      </span>
    </>
  );
}
