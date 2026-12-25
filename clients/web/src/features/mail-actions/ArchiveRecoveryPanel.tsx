import { ArchiveRestore, TriangleAlert } from "lucide-react";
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
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { cn } from "@/lib/utils";

import {
  ARCHIVE_JOURNAL_CHANGED,
  awaitsPerson,
  queryArchive,
  retainedArchives,
  submitArchive,
  type ArchiveOperation,
} from "./archiveRecovery";

export function ArchiveRecoveryPanel({ compact = false }: { compact?: boolean }) {
  const [operations, setOperations] = useState<ArchiveOperation[]>([]);
  const [journalError, setJournalError] = useState<string | null>(null);
  const [requestError, setRequestError] = useState<string | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  useEffect(() => {
    const refresh = () => {
      try {
        setOperations(retainedArchives().filter(awaitsPerson));
        setJournalError(null);
      } catch (caught) {
        setJournalError(String(caught));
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
    setRequestError(null);
    try {
      await (submit ? submitArchive(operation) : queryArchive(operation));
    } catch (caught) {
      setRequestError(String(caught));
    } finally {
      setBusy(null);
    }
  }
  const errors = [...new Set([requestError, journalError])].filter((error) => error !== null);
  if (operations.length === 0 && errors.length === 0) return null;
  return (
    <ArchiveRecoveryDialog
      operations={operations}
      errors={errors}
      busy={busy}
      recover={recover}
      compact={compact}
    />
  );
}

function ArchiveRecoveryDialog({
  operations,
  errors,
  busy,
  recover,
  compact,
}: {
  operations: ArchiveOperation[];
  errors: string[];
  busy: string | null;
  recover: (operation: ArchiveOperation, submit: boolean) => Promise<void>;
  compact: boolean;
}) {
  const [open, setOpen] = useState(false);
  const { toasts } = useSonner();
  const hasError = errors.length > 0;
  const label = hasError
    ? "Archive recovery needs attention"
    : `Archive recovery (${operations.length})`;
  useEffect(() => {
    if (!open) return;
    const activeIds = new Set([...toast.getToasts(), ...toasts].map((item) => item.id));
    for (const { identity } of operations) {
      if (activeIds.has(identity.operation_id)) toast.dismiss(identity.operation_id);
    }
  }, [open, operations, toasts]);

  const trigger = (
    <DialogTrigger asChild>
      <Button
        type="button"
        size={compact ? "icon-sm" : "sm"}
        variant="outline"
        className={cn("shrink-0", !compact && "h-8 gap-1 max-sm:px-1.5 max-sm:text-xs")}
        aria-label={label}
        data-archive-recovery
      >
        {compact ? (
          <RecoveryMark hasError={hasError} />
        ) : (
          <>
            <span className="hidden sm:inline">Archive recovery</span>
            <span className="max-[359px]:hidden sm:hidden">Recovery</span>
            <ArchiveRestore className="hidden size-3.5 max-[359px]:block" aria-hidden="true" />
            {hasError ? <RecoveryMark hasError /> : <span>({operations.length})</span>}
          </>
        )}
      </Button>
    </DialogTrigger>
  );

  return (
    <Dialog open={open} onOpenChange={setOpen}>
      {compact ? (
        <Tooltip>
          <TooltipTrigger asChild>{trigger}</TooltipTrigger>
          <TooltipContent side="right">{label}</TooltipContent>
        </Tooltip>
      ) : (
        trigger
      )}
      {hasError && !open && (
        <span className="sr-only" role="alert">
          {label}
        </span>
      )}
      <DialogContent className="flex max-h-[80dvh] flex-col">
        <DialogTitle>Archive recovery</DialogTitle>
        <DialogDescription>
          Query outcome before deciding whether to submit or retry.
        </DialogDescription>
        <div className="min-h-0 overflow-y-auto">
          {hasError && (
            <div role="alert">
              {errors.map((error) => (
                <p key={error}>{error}</p>
              ))}
            </div>
          )}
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

function RecoveryMark({ hasError }: { hasError: boolean }) {
  return hasError ? (
    <TriangleAlert className="size-3.5 text-destructive" aria-hidden="true" />
  ) : (
    <ArchiveRestore className="size-3.5" aria-hidden="true" />
  );
}
