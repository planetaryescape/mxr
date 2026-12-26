import { toast } from "sonner";

import { UndoLabel } from "@/components/ui/sonner";
import { plural } from "@/lib/format";
import { cn } from "@/lib/utils";
import { useBulkProgress, type BulkBatch } from "@/state/bulkProgressStore";

export type ReportProgress = (completed: number, total: number) => void;

export interface BulkProgress {
  start: () => void;
  undoWhenDone: () => void;
  report: ReportProgress;
  finish: () => string | null;
}

let sequence = 0;

function warnBeforeLeaving(event: BeforeUnloadEvent): void {
  event.preventDefault();
}

export function startBulkProgress(
  title: string,
  total: number,
  onUndo?: () => void,
  needsPage = false,
): BulkProgress {
  const id = (sequence += 1);
  const { toastId, batches } = useBulkProgress.getState();
  const shown = toastId ?? `bulk-${id}`;
  const running = [
    ...batches,
    { id, title, completed: 0, total, running: false, undoing: false, needsPage, onUndo },
  ];
  useBulkProgress.setState({ toastId: shown, batches: running });
  show(shown, running);
  if (needsPage) window.addEventListener("beforeunload", warnBeforeLeaving);
  let finished = false;
  const change = (update: (batch: BulkBatch) => Partial<BulkBatch>) =>
    useBulkProgress.setState((state) => ({
      batches: state.batches.map((batch) =>
        batch.id === id ? { ...batch, ...update(batch) } : batch,
      ),
    }));
  return {
    start: () => change(() => ({ running: true })),
    undoWhenDone: () => {
      if (finished) return;
      window.addEventListener("beforeunload", warnBeforeLeaving);
      change(() => ({ undoing: true, needsPage: true }));
      show(shown, useBulkProgress.getState().batches);
    },
    report: (completed, latestTotal) => {
      if (finished) return;
      change((batch) => ({
        running: true,
        total: latestTotal,
        completed: Math.max(batch.completed, Math.min(completed, latestTotal)),
      }));
    },
    finish: () => {
      if (finished) return null;
      finished = true;
      const left = useBulkProgress.getState().batches.filter((batch) => batch.id !== id);
      useBulkProgress.setState({ toastId: left.length > 0 ? shown : null, batches: left });
      if (!left.some((batch) => batch.needsPage)) {
        window.removeEventListener("beforeunload", warnBeforeLeaving);
      }
      const open = toast.getToasts();
      if (!open.some((item) => item.id === shown)) return null;
      if (left.length > 0) {
        show(shown, left);
        return null;
      }
      if (open.length === 1) return shown;
      toast.dismiss(shown);
      return null;
    },
  };
}

function show(id: string, batches: readonly BulkBatch[]): void {
  const only = batches.length === 1 ? batches[0] : undefined;
  const undo = only && !only.undoing ? only.onUndo : undefined;
  toast.loading(only ? only.title : `Making ${plural(batches.length, "change")}`, {
    id,
    description: <BulkMeters />,
    action: undo
      ? {
          label: <UndoLabel />,
          onClick: (event) => {
            event.preventDefault();
            undo();
          },
        }
      : undefined,
  });
}

export function BulkMeters() {
  const batches = useBulkProgress((state) => state.batches);
  return (
    <span className="mt-1.5 block space-y-2">
      {batches.map((batch) => (
        <BulkMeter key={batch.id} batch={batch} named={batches.length > 1} />
      ))}
    </span>
  );
}

export function ProgressBar({
  label,
  completed,
  total,
  className,
}: {
  label: string;
  completed: number;
  total: number;
  className?: string;
}) {
  const share = total > 0 ? completed / total : 0;
  return (
    <span
      role="progressbar"
      aria-label={label}
      aria-valuemin={0}
      aria-valuemax={total}
      aria-valuenow={completed}
      className={cn("block h-1 w-full overflow-hidden rounded-sm bg-rule", className)}
    >
      <span
        className="block h-full w-full origin-left bg-signal transition-transform duration-slow motion-reduce:transition-none"
        style={{ transform: `scaleX(${share})` }}
      />
    </span>
  );
}

function BulkMeter({ batch, named }: { batch: BulkBatch; named: boolean }) {
  const { title, completed, total, running, undoing } = batch;
  return (
    <span className="block">
      {named ? <span className="block">{title}</span> : null}
      <ProgressBar
        label={title}
        completed={completed}
        total={total}
        className={
          running && completed < total ? "animate-pulse motion-reduce:animate-none" : undefined
        }
      />
      <span aria-hidden className="mt-1 block tabular-nums">
        {named && !running
          ? "Waiting for the change before it"
          : `${completed.toLocaleString()} of ${total.toLocaleString()}`}
      </span>
      <span role="status" className="block">
        {undoing ? "Undoing when this finishes" : null}
      </span>
    </span>
  );
}
