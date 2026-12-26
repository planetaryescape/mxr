import { ChevronRight } from "lucide-react";
import { useState } from "react";

import { ModeFrame } from "@/components/ModeFrame";
import { PageEmpty } from "@/components/PageParts";
import { Button } from "@/components/ui/button";
import { openMovePicker } from "@/features/arrivals/moves";
import { openMailDialog } from "@/features/mail-actions/mailDialogStore";
import { refuseWhileDaemonDown } from "@/lib/daemonAvailability";
import { formatReceived } from "@/lib/format";
import type { TodoRunway } from "./api";

type UncertaintyProps = {
  items: TodoRunway["might_need_you"];
  onOpenSource: (threadId: string) => void;
};

export function TodoUncertainty({ items, onOpenSource }: UncertaintyProps) {
  const [open, setOpen] = useState(false);
  if (!items?.length) return null;
  return (
    <section aria-label="Might need you" className="mt-4" data-testid="might-need-you">
      <button
        type="button"
        aria-expanded={open}
        data-testid="might-need-you-toggle"
        onClick={() => setOpen(!open)}
        className="type-eyebrow mx-5 inline-flex min-h-7 pointer-coarse:min-h-11 items-center gap-1.5 text-text-2 hover:text-text-1"
      >
        Might need you <span className="font-normal tabular-nums">{items.length}</span>
        <ChevronRight aria-hidden className={open ? "size-3.5 rotate-90" : "size-3.5"} />
      </button>
      {open ? (
        <ul className="mx-2 mt-1 grid gap-0.5">
          {items.map((item) => (
            <li
              key={item.asks.message_id}
              className="type-body grid gap-1 rounded-lg px-3 py-2 hover:bg-subtle"
            >
              <button
                type="button"
                className="text-left font-medium text-text-1 hover:underline"
                onClick={() => onOpenSource(item.thread_id)}
              >
                {item.subject || "Open the source email"}
              </button>
              {item.sender_name || item.sender_email ? (
                <p className="type-meta text-text-2">
                  {item.sender_name || item.sender_email}
                  {item.date ? <> · {formatReceived(item.date)}</> : null}
                </p>
              ) : null}
              {item.asks.units
                .filter((unit) => unit.answer === "not_sure")
                .map((unit) => (
                  <blockquote key={unit.unit} className="border-l border-rule pl-3 text-text-2">
                    {unit.quote ?? "Open the source email to review this request."}
                  </blockquote>
                ))}
              <div className="flex flex-wrap items-center gap-1.5 pt-0.5">
                <Button
                  type="button"
                  size="xs"
                  variant="outline"
                  onClick={() => {
                    if (refuseWhileDaemonDown("add a to-do")) return;
                    openMailDialog({
                      kind: "todo-make",
                      messageId: item.asks.message_id,
                      suggestion: item.subject || "",
                      subject: item.subject || undefined,
                    });
                  }}
                >
                  Add to Todos
                </Button>
                <Button
                  type="button"
                  size="xs"
                  variant="ghost"
                  onClick={() =>
                    openMovePicker({
                      messageId: item.asks.message_id,
                      label: item.subject || "(no subject)",
                      here: "todo",
                    })
                  }
                >
                  Move it…
                </Button>
              </div>
            </li>
          ))}
        </ul>
      ) : null}
    </section>
  );
}

export function TodoEmptyRunway({
  runway,
  lead,
  addOne,
  onOpenSource,
}: {
  runway: Pick<TodoRunway, "might_need_you">;
  lead: string;
  addOne: string;
  onOpenSource: UncertaintyProps["onOpenSource"];
}) {
  const waiting = Boolean(runway.might_need_you?.length);
  return (
    <div className="min-h-0 flex-1 overflow-y-auto pb-6">
      <PageEmpty
        framed
        glyph="todo"
        title={waiting && lead ? lead : "Nothing here yet"}
        body={waiting ? addOne : [lead, addOne].filter(Boolean).join(" ")}
      />
      <ModeFrame>
        <TodoUncertainty items={runway.might_need_you} onOpenSource={onOpenSource} />
      </ModeFrame>
    </div>
  );
}
