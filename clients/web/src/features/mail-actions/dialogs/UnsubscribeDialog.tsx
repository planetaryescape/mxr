import { useQuery } from "@tanstack/react-query";
import { Archive, Loader2, MailX } from "lucide-react";
import { toast } from "sonner";

import { KeyChip } from "@/components/KeyChip";
import { UNDO_TOAST_DURATION_MS } from "@/components/ui/sonner";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { unsubscribeAndClearSender, unsubscribeFromSender } from "@/features/mailbox/api";
import { parseAddress, plural } from "@/lib/format";
import { useUndo } from "@/state/undoStore";

import { invalidateMailQueries } from "../mailMutations";
import { performUndo, registerUndo } from "../mailUndo";
import type { MailTarget } from "../target";
import {
  announceUnsubscribed,
  archivedMessage,
  openPreviewedPage,
  pageToFinish,
  remindUnopenedPage,
} from "../unsubscribePage";
import { announceMovedOverlayKey, optionLetter, pressedOverlayKey } from "@/lib/keys/overlayKeys";
import { useKeymapVersion } from "@/state/keymapStore";

export function UnsubscribeDialog({
  target,
  onDone,
  onClose,
}: {
  target: MailTarget;
  onDone?: () => void;
  onClose: () => void;
}) {
  useKeymapVersion();
  const sender = parseAddress(target.primary?.sender_detail ?? target.primary?.sender);
  const address = sender.email ?? "";
  const preview = useQuery({
    queryKey: ["unsubscribe-preview", address, target.accountId],
    queryFn: () =>
      unsubscribeAndClearSender({ address, accountId: target.accountId, dryRun: true }),
    enabled: Boolean(address),
    staleTime: 0,
  });
  const result = preview.data?.result;
  const count = result?.message_count ?? 0;
  const noMethod = result?.status === "no_method" || result?.method === "None";
  const how = describeMethod(result?.method);

  const unsubscribeOnly = () => {
    if (!target.primary) return;
    onClose();
    unsubscribeFromSender({ messageId: target.primary.id })
      .then((response) => announceUnsubscribed(sender.name ?? address, response.open_url))
      .catch((error: Error) =>
        toast.error("Unsubscribe not finished", { description: error.message }),
      );
  };

  const unsubscribeAndArchive = () => {
    const opened = openPreviewedPage(result);
    onClose();
    onDone?.();
    unsubscribeAndClearSender({
      address,
      accountId: target.accountId,
      archiveOnNoMethod: noMethod,
      previewToken: result?.preview_token ?? undefined,
    })
      .then((response) => {
        const outcome = response.result;
        if (!response.ok || !outcome) {
          toast.error("Unsubscribe not finished", {
            description: outcome?.error ?? "mxr got no answer",
          });
          return;
        }
        const mutationId = outcome.mutation_id;
        const archived = plural(outcome.archived_count, "message");
        const undo = mutationId
          ? registerUndo((expiresAt, toastId) => performUndo(mutationId, expiresAt, toastId), {
              mutationId,
              title: `Archived ${archived} from ${sender.name ?? address}`,
            })
          : null;
        if (!undo) useUndo.getState().recordNoUndo();
        const page = pageToFinish(outcome);
        toast.success(archivedMessage(archived, page, opened, noMethod), {
          duration: undo ? UNDO_TOAST_DURATION_MS : undefined,
          action: undo ? { label: "Undo archive", onClick: () => void undo() } : undefined,
        });
        remindUnopenedPage(sender.name ?? address, page, opened);
        void invalidateMailQueries();
      })
      .catch((error: Error) =>
        toast.error("Unsubscribe not finished", { description: error.message }),
      );
  };

  return (
    <Dialog open onOpenChange={(open) => !open && onClose()}>
      <DialogContent
        className="max-w-md"
        onKeyDown={(event) => {
          if (event.key === "Enter" && event.target instanceof HTMLButtonElement) return;
          if (pressedOverlayKey(event, "unsubscribe.confirm")) {
            event.preventDefault();
            unsubscribeOnly();
          } else if (pressedOverlayKey(event, "unsubscribe.and-archive")) {
            event.preventDefault();
            if (!preview.isLoading && !preview.isError && address) unsubscribeAndArchive();
          } else if (pressedOverlayKey(event, "overlay.no")) {
            event.preventDefault();
            onClose();
          } else if (announceMovedOverlayKey(event, "unsubscribe")) {
            event.preventDefault();
          }
        }}
      >
        <DialogHeader>
          <DialogTitle>Unsubscribe from {sender.name ?? address}?</DialogTitle>
          <DialogDescription className="text-xs tabular-nums">{address}</DialogDescription>
        </DialogHeader>
        <div className="grid gap-2">
          <button
            type="button"
            onClick={unsubscribeOnly}
            className="flex items-center gap-3 rounded-md border border-border px-3 py-2.5 text-left hover:border-primary/60 hover:bg-accent"
          >
            <MailX className="size-4 text-muted-foreground" />
            <span className="flex-1">
              <span className="block text-sm font-medium">Unsubscribe</span>
              <span className="block text-2xs text-muted-foreground">
                {how ? `${how}. ` : ""}Keep the mail you already have
              </span>
            </span>
            <KeyChip>{optionLetter("unsubscribe.confirm")}</KeyChip>
          </button>
          <button
            type="button"
            onClick={unsubscribeAndArchive}
            disabled={preview.isLoading || preview.isError || !address}
            className="flex items-center gap-3 rounded-md border border-border px-3 py-2.5 text-left hover:border-primary/60 hover:bg-accent disabled:opacity-60"
          >
            {preview.isLoading ? (
              <Loader2 className="size-4 animate-spin text-muted-foreground" />
            ) : (
              <Archive className="size-4 text-muted-foreground" />
            )}
            <span className="flex-1">
              <span className="block text-sm font-medium">
                Unsubscribe and archive{" "}
                {preview.isLoading || preview.isError ? "their mail" : plural(count, "message")}
              </span>
              <span className="block text-2xs text-muted-foreground">
                {preview.isError
                  ? `Preview failed: ${preview.error.message}`
                  : noMethod
                    ? "No unsubscribe link found; this only archives"
                    : "Its newsletters leave the inbox. Other mail from this address stays."}
              </span>
            </span>
            <KeyChip>{optionLetter("unsubscribe.and-archive")}</KeyChip>
          </button>
          {preview.isError ? (
            <button
              type="button"
              onClick={() => void preview.refetch()}
              className="type-meta w-fit px-1 text-text-2 underline underline-offset-2 hover:text-text-1"
            >
              Try preview again
            </button>
          ) : null}
        </div>
      </DialogContent>
    </Dialog>
  );
}

function describeMethod(method: unknown): string | null {
  if (!method || method === "None") return null;
  if (typeof method !== "object") return null;
  const record = method as Record<string, { url?: string; address?: string }>;
  if (record.OneClick) return "One-click unsubscribe";
  if (record.Mailto) return `Sends an email to ${record.Mailto.address ?? "the list"}`;
  if (record.HttpLink || record.BodyLink) return "Opens the sender's unsubscribe page";
  return null;
}
