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
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { openMovePicker } from "@/features/arrivals/moves";
import { updateMoveSubject } from "@/features/arrivals/moveSubjects";
import { cn } from "@/lib/utils";

import { letGoRequest, type UpdateLine, type UpdateSetting } from "./api";
import { displaySourceName, SETTING_LABEL, SETTINGS } from "./digestView";
import type { LetGoSelection } from "./updatesVerbs";
import { pressedOverlayKey } from "@/lib/keys/overlayKeys";

export function LetGoAllDialog({
  open,
  onOpenChange,
  account,
  cut,
  source,
  onConfirm,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  account: string | null;
  cut: string;
  source?: UpdateLine | null;
  onConfirm: (selection: LetGoSelection) => void;
}) {
  const scope = source ? { account: source.account_id, sourceKey: source.source_key } : { account };
  const preview = useQuery({
    queryKey: ["updates-let-go-preview", scope.account ?? "all", cut, source?.source_key ?? ""],
    queryFn: () => letGoRequest({ ...scope, cut, dryRun: true }),
    enabled: open,
    staleTime: 0,
    gcTime: 0,
  });
  const result = preview.data;
  return (
    <AlertDialog open={open} onOpenChange={onOpenChange}>
      <AlertDialogContent
        data-testid="updates-let-go-dialog"
        onKeyDown={(event) => {
          if (event.ctrlKey || event.metaKey || event.altKey) return;
          if (pressedOverlayKey(event, "overlay.yes") && result && result.message_count > 0) {
            event.preventDefault();
            onOpenChange(false);
            onConfirm(result);
          } else if (pressedOverlayKey(event, "overlay.no")) {
            event.preventDefault();
            onOpenChange(false);
          }
        }}
      >
        <AlertDialogHeader>
          <AlertDialogTitle>
            {result ? `${result.line.replace(/\.$/, "")}?` : "Counting what to let go…"}
          </AlertDialogTitle>
          <AlertDialogDescription>
            {preview.isError
              ? `Preview failed: ${preview.error.message}`
              : result
                ? "Mail that arrived after the cut stays. Undo puts it all back."
                : "Checking which emails this covers."}
          </AlertDialogDescription>
        </AlertDialogHeader>
        {preview.isLoading ? (
          <Loader2 className="mx-auto size-4 animate-spin text-muted-foreground" />
        ) : null}
        <AlertDialogFooter>
          <AlertDialogCancel>Cancel</AlertDialogCancel>
          {preview.isError ? (
            <Button variant="outline" onClick={() => void preview.refetch()}>
              Try again
            </Button>
          ) : null}
          {result && result.message_count > 0 ? (
            <AlertDialogAction
              autoFocus
              data-testid="updates-let-go-confirm"
              onClick={() => {
                onOpenChange(false);
                onConfirm(result);
              }}
            >
              Let go
            </AlertDialogAction>
          ) : null}
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>
  );
}

export function TuneDialog({
  line,
  onOpenChange,
  onChoose,
}: {
  line: UpdateLine | null;
  onOpenChange: (open: boolean) => void;
  onChoose: (line: UpdateLine, setting: UpdateSetting) => void;
}) {
  return (
    <Dialog open={line !== null} onOpenChange={onOpenChange}>
      <DialogContent data-testid="updates-tune-dialog" className="max-w-sm">
        <DialogHeader>
          <DialogTitle>Tune {line ? displaySourceName(line.source_name) : null}</DialogTitle>
          <DialogDescription>How this source reaches you. Undo puts it back.</DialogDescription>
        </DialogHeader>
        {/* A picker (blueprint 35's overlay grammar): j, k and the arrows
            move between the choices, Enter takes the focused one. */}
        <div
          className="grid gap-1.5"
          onKeyDown={(event) => {
            if (event.metaKey || event.ctrlKey || event.altKey) return;
            const step = pressedOverlayKey(event, "overlay.down")
              ? 1
              : pressedOverlayKey(event, "overlay.up")
                ? -1
                : 0;
            if (step === 0) return;
            event.preventDefault();
            const buttons = [...event.currentTarget.querySelectorAll("button")];
            const at = buttons.findIndex((button) => button === document.activeElement);
            buttons[Math.max(0, Math.min(buttons.length - 1, at + step))]?.focus();
          }}
        >
          {SETTINGS.map((setting) => (
            <Button
              key={setting}
              variant="outline"
              className={cn(
                "justify-start",
                line?.setting === setting && "border-primary text-foreground",
              )}
              aria-pressed={line?.setting === setting}
              onClick={() => {
                if (!line) return;
                onOpenChange(false);
                onChoose(line, setting);
              }}
            >
              {SETTING_LABEL[setting]}
            </Button>
          ))}
          {line && updateMoveSubject(line) ? (
            <Button
              variant="ghost"
              className="mt-1 justify-start text-text-2 hover:text-text-1"
              onClick={() => {
                const subject = updateMoveSubject(line);
                onOpenChange(false);
                if (subject) openMovePicker(subject, true);
              }}
            >
              Move sender to another mode…
            </Button>
          ) : null}
        </div>
      </DialogContent>
    </Dialog>
  );
}
