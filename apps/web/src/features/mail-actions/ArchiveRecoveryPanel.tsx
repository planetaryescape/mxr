import { ArchiveRestore } from "lucide-react";
import { useEffect, useState } from "react";
import { toast, useSonner } from "sonner";

import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogTitle,
  DialogTrigger,
} from "@/components/ui/dialog";

import {
  ARCHIVE_JOURNAL_CHANGED,
  needsRecovery,
  queryArchive,
  retainedArchives,
  submitArchive,
  type ArchiveOperation,
} from "./archiveRecovery";

export function ArchiveRecoveryPanel() {
  const [operations, setOperations] = useState<ArchiveOperation[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  useEffect(() => {
    const refresh = () => {
      try {
        setOperations(retainedArchives().filter(needsRecovery));
      } catch (caught) {
        setError(String(caught));
      }
    };
    refresh();
    window.addEventListener(ARCHIVE_JOURNAL_CHANGED, refresh);
    window.addEventListener("storage", refresh);
    return () => {
      window.removeEventListener(ARCHIVE_JOURNAL_CHANGED, refresh);
      window.removeEventListener("storage", refresh);
    };
  }, []);
  async function recover(operation: ArchiveOperation, submit: boolean) {
    setBusy(operation.identity.operation_id);
    setError(null);
    try {
      await (submit ? submitArchive(operation) : queryArchive(operation));
    } catch (caught) {
      setError(String(caught));
    } finally {
      setBusy(null);
    }
  }
  if (operations.length === 0 && !error) return null;
  return (
    <ArchiveRecoveryDialog operations={operations} error={error} busy={busy} recover={recover} />
  );
}

function ArchiveRecoveryDialog({
  operations,
  error,
  busy,
  recover,
}: {
  operations: ArchiveOperation[];
  error: string | null;
  busy: string | null;
  recover: (operation: ArchiveOperation, submit: boolean) => Promise<void>;
}) {
  const [open, setOpen] = useState(false);
  const { toasts } = useSonner();
  useEffect(() => {
    if (!open) return;
    const activeIds = new Set([...toast.getToasts(), ...toasts].map((item) => item.id));
    for (const { identity } of operations) {
      if (activeIds.has(identity.operation_id)) toast.dismiss(identity.operation_id);
    }
  }, [open, operations, toasts]);

  return (
    <Dialog open={open} onOpenChange={setOpen}>
      <DialogTrigger asChild>
        <Button
          type="button"
          size="sm"
          variant="outline"
          className="h-8 shrink-0 gap-1 max-sm:px-1.5 max-sm:text-xs"
          aria-label={`Archive recovery (${operations.length})`}
          data-archive-recovery
        >
          <span className="hidden sm:inline">Archive recovery</span>
          <span className="max-[359px]:hidden sm:hidden">Recovery</span>
          <ArchiveRestore className="hidden size-3.5 max-[359px]:block" aria-hidden="true" />
          <span>({operations.length})</span>
        </Button>
      </DialogTrigger>
      <DialogContent className="flex max-h-[80dvh] flex-col">
        <DialogTitle>Archive recovery</DialogTitle>
        <DialogDescription>
          Query outcome before deciding whether to submit or retry.
        </DialogDescription>
        <div className="min-h-0 overflow-y-auto">
          {error && <p role="alert">{error}</p>}
          {operations.map((operation) => (
            <section
              key={operation.identity.operation_id}
              className="mt-3 border-t border-border pt-2"
            >
              <p className="break-all font-mono text-xs">{operation.identity.operation_id}</p>
              <p>
                {operation.accepted
                  ? `Last known: Archive accepted${operation.running ? " and running" : ""}.`
                  : "Last known: review only; submission may have been accepted."}
              </p>
              <ul>
                {operation.items.map((item) => (
                  <li key={item.message_id} className="break-all text-xs">
                    {item.message_id}: {item.state}
                    {item.reason ? ` — ${item.reason}` : ""}
                  </li>
                ))}
              </ul>
              <button
                type="button"
                disabled={busy !== null}
                onClick={() => void recover(operation, false)}
              >
                Query outcome
              </button>
              {!operation.accepted && (
                <button
                  type="button"
                  disabled={busy !== null}
                  className="ml-3"
                  onClick={() => void recover(operation, true)}
                >
                  Submit reviewed selection
                </button>
              )}
              {operation.accepted && operation.items.some((item) => item.state === "pending") && (
                <button
                  type="button"
                  disabled={busy !== null}
                  className="ml-3"
                  onClick={() => void recover(operation, true)}
                >
                  Resume undispatched items
                </button>
              )}
              {operation.items.some((item) => item.state === "unknown") && (
                <p>Provider acceptance is uncertain. Query again; do not repeat this effect.</p>
              )}
            </section>
          ))}
        </div>
      </DialogContent>
    </Dialog>
  );
}
