import { ModeFrame } from "@/components/ModeFrame";
import { PageEmpty } from "@/components/PageParts";
import { Button } from "@/components/ui/button";
import { openMovePicker } from "@/features/arrivals/moves";
import { openMailDialog } from "@/features/mail-actions/mailDialogStore";
import { refuseWhileDaemonDown } from "@/lib/daemonAvailability";
import type { TodoRunway } from "./api";

type UncertaintyProps = {
  items: TodoRunway["might_need_you"];
  onOpenSource: (threadId: string) => void;
};

export function TodoUncertainty({ items, onOpenSource }: UncertaintyProps) {
  if (!items?.length) return null;
  return (
    <details className="mx-5 mt-5" data-testid="might-need-you">
      <summary className="cursor-pointer text-text-2">Might need you · {items.length}</summary>
      <ul className="mt-2 grid gap-3">
        {items.map((item) => (
          <li
            key={item.asks.message_id}
            className="space-y-1.5 rounded-md border border-rule-soft px-3 py-2"
          >
            <button
              type="button"
              className="text-left text-text-1 underline"
              onClick={() => onOpenSource(item.thread_id)}
            >
              {item.subject || "Open the source email"}
            </button>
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
                Move to another mode…
              </Button>
            </div>
          </li>
        ))}
      </ul>
    </details>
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
