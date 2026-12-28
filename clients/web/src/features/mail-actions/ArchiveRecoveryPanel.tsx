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
import { plural } from "@/lib/format";
import { cn } from "@/lib/utils";

import {
  ARCHIVE_JOURNAL_CHANGED,
  archiveOperationResponse,
  awaitsPerson,
  queryArchive,
  retainedArchives,
  submitArchive,
  type ArchiveOperation,
} from "./archiveRecovery";
import { invalidateMailQueries } from "./mailQueryInvalidation";
import { announceSuccess, claimUndo, keepPartialUndo, successMessage } from "./mailUndo";
import { announceFailure } from "./mutationFailure";

export function ArchiveRecoveryPanel({ compact = false }: { compact?: boolean }) {
  const [operations, setOperations] = useState<ArchiveOperation[]>([]);
  const [journalError, setJournalError] = useState<string | null>(null);
  const [requestError, setRequestError] = useState<string | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [checked, setChecked] = useState<string | null>(null);
  useEffect(() => {
    const refresh = () => {
      try {
        setOperations(retainedArchives().filter(awaitsPerson));
        setJournalError(null);
      } catch (caught) {
        setJournalError(textOf(caught));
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
      if (submit) {
        const latest = await untilStopped(operation, await submitArchive(operation));
        await invalidateMailQueries().catch(() => undefined);
        const ids = latest.items.map((item) => item.message_id);
        const response = archiveOperationResponse(latest);
        if (response.ok) {
          const claim = claimUndo({ about: { messageIds: ids } });
          claim.settle(
            announceSuccess("archive", ids, response, claim.run, undefined, latest.name),
          );
        } else if (!latest.running) {
          const changed = (response.result?.succeeded ?? 0) - (response.result?.unchanged ?? 0);
          if (changed > 0) {
            const claim = claimUndo({ about: { messageIds: ids } });
            const toastId = `recovery-partial-${latest.identity.operation_id}`;
            const undo = keepPartialUndo(
              response,
              claim.run,
              successMessage("archive", changed, undefined, latest.name),
              toastId,
            );
            claim.settle(undo);
            announceFailure(
              "archive",
              new Error(response.error ?? "Some messages did not change."),
              {
                undo,
                requested: ids.length,
                name: latest.name,
                toastId,
              },
            );
          }
        }
      } else {
        await queryArchive(operation);
      }
      setChecked(operation.identity.operation_id);
    } catch (caught) {
      setRequestError(textOf(caught));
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
      checked={checked}
      recover={recover}
      compact={compact}
    />
  );
}

function ArchiveRecoveryDialog({
  operations,
  errors,
  busy,
  checked,
  recover,
  compact,
}: {
  operations: ArchiveOperation[];
  errors: string[];
  busy: string | null;
  checked: string | null;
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
          mxr didn't see how these archives ended. Check them before you archive the same messages
          again.
        </DialogDescription>
        <div className="min-h-0 overflow-y-auto">
          {hasError && (
            <div role="alert" className="space-y-1 text-sm text-destructive">
              {errors.map((error) => (
                <p key={error}>{error}</p>
              ))}
            </div>
          )}
          <ul className="divide-y divide-rule">
            {operations.map((operation) => (
              <UnsureArchive
                key={operation.identity.operation_id}
                operation={operation}
                disabled={busy !== null}
                checked={checked === operation.identity.operation_id}
                recover={recover}
              />
            ))}
          </ul>
        </div>
      </DialogContent>
    </Dialog>
  );
}

function UnsureArchive({
  operation,
  disabled,
  checked,
  recover,
}: {
  operation: ArchiveOperation;
  disabled: boolean;
  checked: boolean;
  recover: (operation: ArchiveOperation, submit: boolean) => Promise<void>;
}) {
  const { items, accepted, running, identity, name } = operation;
  const waiting = items.some((item) => item.state === "pending");
  const reasons = [...new Set(items.flatMap((item) => item.reason ?? []))];
  return (
    <li className="space-y-2 py-3">
      <div className="space-y-0.5">
        <p className="text-sm font-medium wrap-anywhere text-text-1">
          {name ?? plural(items.length, "message")}
        </p>
        <p role="status" className="text-xs text-text-2">
          {checked ? "Checked. " : ""}
          {howItStands(operation, checked)}
        </p>
        {reasons.map((reason) => (
          <p key={reason} className="text-xs wrap-anywhere text-text-2">
            {reason}
          </p>
        ))}
      </div>
      <div className="flex flex-wrap gap-2">
        <Button
          type="button"
          size="sm"
          variant="outline"
          disabled={disabled}
          onClick={() => void recover(operation, false)}
        >
          Check again
        </Button>
        {!accepted || (waiting && !running) ? (
          <Button
            type="button"
            size="sm"
            variant="outline"
            disabled={disabled}
            onClick={() => void recover(operation, true)}
          >
            {accepted ? "Archive the rest" : "Archive now"}
          </Button>
        ) : null}
      </div>
      <details className="text-2xs text-muted-foreground">
        <summary className="cursor-default">Details for a bug report</summary>
        <p className="break-all font-mono">{identity.operation_id}</p>
        {items.map((item) => (
          <p key={item.message_id} className="break-all font-mono">
            {item.message_id} {item.state}
          </p>
        ))}
      </details>
    </li>
  );
}

const CHECK_EVERY_MS = 500;
const CHECKS = 60;

async function untilStopped(
  operation: ArchiveOperation,
  latest: ArchiveOperation,
  checksLeft = CHECKS,
): Promise<ArchiveOperation> {
  if (!latest.running || checksLeft === 0) return latest;
  await new Promise((resolve) => setTimeout(resolve, CHECK_EVERY_MS));
  return untilStopped(operation, await queryArchive(operation), checksLeft - 1);
}

function howItStands({ items, accepted, running }: ArchiveOperation, checked: boolean): string {
  if (!accepted)
    return checked
      ? "This archive did not start."
      : "mxr didn't confirm that this archive started.";
  const count = (...states: string[]) => items.filter(({ state }) => states.includes(state)).length;
  const archived = count("completed");
  const unsure = count("unknown", "provider_succeeded");
  const notStarted = count("pending", "not_executed");
  const sofar = `${archived.toLocaleString()} of ${items.length.toLocaleString()} archived`;
  if (running) return `Still running: ${sofar}.`;
  return [
    `${sofar}.`,
    notStarted > 0 ? `${plural(notStarted, "message")} did not change.` : null,
    unsure > 0 ? `The mail server didn't confirm ${plural(unsure, "message")}.` : null,
  ]
    .filter((part) => part !== null)
    .join(" ");
}

function RecoveryMark({ hasError }: { hasError: boolean }) {
  return hasError ? (
    <TriangleAlert className="size-3.5 text-destructive" aria-hidden="true" />
  ) : (
    <ArchiveRestore className="size-3.5" aria-hidden="true" />
  );
}

function textOf(caught: unknown): string {
  return caught instanceof Error ? caught.message : String(caught);
}
