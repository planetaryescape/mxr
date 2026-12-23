import { useQuery } from "@tanstack/react-query";
import { Loader2 } from "lucide-react";

import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from "@/components/ui/alert-dialog";
import { plural } from "@/lib/format";

import { previewSweep, type SweepScope } from "./api";
import { sweepNote, sweepTitle } from "./placeCopy";
import { runSweep } from "./sweep";

export function SweepDialog({
  scope,
  senderLabel,
  onClose,
}: {
  scope: SweepScope;
  senderLabel: string;
  onClose: () => void;
}) {
  const preview = useQuery({
    queryKey: ["sweep-preview", scope.accountId, scope.senderEmail],
    queryFn: () => previewSweep(scope),
    staleTime: 0,
    gcTime: 0,
  });
  const data = preview.data?.preview;
  return (
    <AlertDialog open onOpenChange={(open) => !open && onClose()}>
      <AlertDialogContent data-testid="sweep-dialog">
        <AlertDialogHeader>
          <AlertDialogTitle>
            {data ? sweepTitle(data, senderLabel) : "Counting what to sweep…"}
          </AlertDialogTitle>
          <AlertDialogDescription>
            {preview.isError
              ? `Preview failed: ${preview.error.message}`
              : data
                ? sweepNote(data)
                : "Asking the daemon for the exact selection."}
          </AlertDialogDescription>
        </AlertDialogHeader>
        {preview.isLoading ? (
          <Loader2 className="mx-auto size-4 animate-spin text-muted-foreground" />
        ) : data && data.count > 0 ? (
          <div className="grid gap-3 text-sm">
            <ul
              aria-label="Sample subjects"
              className="grid gap-0.5 border-l border-border pl-3 text-muted-foreground"
            >
              {data.sample_subjects.map((subject, index) => (
                // oxlint-disable-next-line react/no-array-index-key
                <li key={`${index}-${subject}`} className="truncate">
                  {subject || "(no subject)"}
                </li>
              ))}
              {data.count > data.sample_subjects.length ? (
                <li className="font-mono text-2xs">
                  and {plural(data.count - data.sample_subjects.length, "more")}
                </li>
              ) : null}
            </ul>
          </div>
        ) : null}
        <AlertDialogFooter>
          <AlertDialogCancel>{data?.count === 0 ? "Close" : "Cancel"}</AlertDialogCancel>
          {data && data.count > 0 ? (
            <AlertDialogAction
              autoFocus
              onClick={() => {
                onClose();
                void runSweep(scope, data, senderLabel);
              }}
            >
              {`Archive ${plural(data.count, "message")}`}
            </AlertDialogAction>
          ) : null}
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>
  );
}
