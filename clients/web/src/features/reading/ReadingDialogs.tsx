import { useQuery } from "@tanstack/react-query";
import { Archive, Loader2, MailX } from "lucide-react";
import { useState } from "react";
import { toast } from "sonner";

import { KeyChip } from "@/components/KeyChip";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { commitUnsubscribePreview, unsubscribeAndClearSender } from "@/features/mailbox/api";
import { claimUndo, offerUndo, performUndo } from "@/features/mail-actions/mailUndo";
import type { UndoNotice } from "@/features/mail-actions/undoNotice";
import { doneModeRequest } from "@/features/modes/modeDone";
import {
  announceUnsubscribePage,
  OPEN_PAGE_STATUS,
  openPreviewedPage,
} from "@/features/mail-actions/unsubscribePage";
import { plural } from "@/lib/format";

import type { ReadingSource } from "./api";
import { unsubscribeMethodLine, unsubscribePreview } from "./readingView";
import { letGo, refreshReading } from "./readingVerbs";
import { announceMovedOverlayKey, optionLetter, pressedOverlayKey } from "@/lib/keys/overlayKeys";
import { useKeymapVersion } from "@/state/keymapStore";

const IRREVERSIBLE = "This can't be undone from mxr; you'd resubscribe on their site.";

function announceCleared(message: string | UndoNotice, mutationId: string | null | undefined) {
  const claim = claimUndo();
  claim.settle(
    offerUndo(
      "archive",
      message,
      `unsubscribe-${mutationId}`,
      mutationId ? (expiresAt, toastId) => performUndo(mutationId, expiresAt, toastId) : null,
      claim.run,
      mutationId ?? undefined,
    ),
  );
}

export function ReadingUnsubscribeDialog({
  source,
  onClose,
}: {
  source: ReadingSource;
  onClose: () => void;
}) {
  useKeymapVersion();
  const [busy, setBusy] = useState(false);
  const preview = useQuery({
    queryKey: ["reading", "unsubscribe-preview", source.account_id, source.sender_email],
    queryFn: () =>
      unsubscribeAndClearSender({
        address: source.sender_email,
        accountId: source.account_id,
        dryRun: true,
      }),
    staleTime: 0,
  });
  const ready = preview.isFetching ? null : unsubscribePreview(preview);
  const count = ready?.count ?? preview.data?.result?.message_count;

  async function commitUnsubscribe(archive: boolean) {
    if (!ready || busy) return;
    setBusy(true);
    const opened = openPreviewedPage(preview.data?.result);
    try {
      const answer = await commitUnsubscribePreview({
        address: source.sender_email,
        accountId: source.account_id,
        previewToken: ready.token,
        archive,
      });
      const result = answer.result;
      const page = result?.status === OPEN_PAGE_STATUS ? result.open_url : null;
      if (result?.error) {
        toast.error(`Couldn't unsubscribe from ${source.name}`, { description: result.error });
      } else if (result && page) {
        if (archive && result.archived_count > 0) {
          announceCleared(
            `Let go of ${plural(result.archived_count, "issue")} from ${source.name}`,
            result.mutation_id,
          );
        }
        announceUnsubscribePage(source.name, page, opened);
      } else if (archive && result && result.archived_count > 0) {
        announceCleared(
          {
            title: `Unsubscribed from ${source.name} and let go of ${plural(result.archived_count, "issue")}`,
            detail: "Undo brings the issues back. You stay unsubscribed.",
          },
          result.mutation_id,
        );
      } else {
        toast.success(`Unsubscribed from ${source.name}`);
      }
      await refreshReading();
      onClose();
    } catch (error) {
      toast.error(`Couldn't unsubscribe from ${source.name}`, {
        description: error instanceof Error ? error.message : String(error),
      });
    } finally {
      setBusy(false);
    }
  }

  const clearLabel =
    count != null
      ? `Unsubscribe and clear ${plural(count, "issue")}`
      : "Unsubscribe and clear its issues";

  return (
    <Dialog open onOpenChange={(open) => !open && onClose()}>
      <DialogContent
        className="max-w-md grid-cols-[minmax(0,1fr)]"
        data-testid="reading-unsubscribe"
        onKeyDown={(event) => {
          if (event.key === "Enter" && event.target instanceof HTMLButtonElement) return;
          if (pressedOverlayKey(event, "unsubscribe.confirm")) {
            event.preventDefault();
            void commitUnsubscribe(false);
          } else if (pressedOverlayKey(event, "unsubscribe.and-archive")) {
            event.preventDefault();
            void commitUnsubscribe(true);
          } else if (pressedOverlayKey(event, "overlay.no")) {
            event.preventDefault();
            onClose();
          } else if (announceMovedOverlayKey(event, "unsubscribe")) {
            event.preventDefault();
          }
        }}
      >
        <DialogHeader>
          <DialogTitle>Unsubscribe from {source.name}?</DialogTitle>
          <DialogDescription data-testid="unsubscribe-evidence">
            {source.evidence}.
          </DialogDescription>
        </DialogHeader>
        <ul className="grid gap-1.5 text-sm text-foreground/90">
          <li data-testid="unsubscribe-method">
            {preview.isLoading
              ? "Checking how to unsubscribe…"
              : preview.isError
                ? `Couldn't check: ${preview.error instanceof Error ? preview.error.message : String(preview.error)}`
                : unsubscribeMethodLine(ready?.method ?? "none")}
          </li>
          <li data-testid="unsubscribe-count">
            {preview.isLoading ? (
              <span className="inline-flex items-center gap-1.5 text-muted-foreground">
                <Loader2 className="size-3.5 animate-spin" /> Counting its mail…
              </span>
            ) : count != null ? (
              `Also lets go of ${plural(count, "issue")} from it.`
            ) : (
              "Its issues are let go of too."
            )}
          </li>
          <li data-testid="unsubscribe-irreversible" className="text-muted-foreground">
            {IRREVERSIBLE}
          </li>
        </ul>
        <div className="grid gap-2">
          <button
            type="button"
            data-testid="unsubscribe-just"
            onClick={() => void commitUnsubscribe(false)}
            disabled={busy || !ready}
            className="flex items-center gap-3 rounded-md border border-border px-3 py-2.5 text-left hover:border-primary/60 hover:bg-accent disabled:opacity-60"
          >
            <MailX className="size-4 text-muted-foreground" />
            <span className="flex-1">
              <span className="block text-sm font-medium">
                Just unsubscribe — keep what you have
              </span>
            </span>
            <KeyChip>{optionLetter("unsubscribe.confirm")}</KeyChip>
          </button>
          <button
            type="button"
            data-testid="unsubscribe-clear"
            onClick={() => void commitUnsubscribe(true)}
            disabled={busy || !ready}
            className="flex items-center gap-3 rounded-md border border-border px-3 py-2.5 text-left hover:border-primary/60 hover:bg-accent disabled:opacity-60"
          >
            {preview.isLoading ? (
              <Loader2 className="size-4 animate-spin text-muted-foreground" />
            ) : (
              <Archive className="size-4 text-muted-foreground" />
            )}
            <span className="flex-1">
              <span className="block text-sm font-medium">{clearLabel}</span>
              <span className="block text-2xs text-muted-foreground">
                Marks them read and archives them
              </span>
            </span>
            <KeyChip>{optionLetter("unsubscribe.and-archive")}</KeyChip>
          </button>
        </div>
        <DialogFooter>
          <Button variant="outline" size="sm" onClick={onClose}>
            Keep it
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

export function LetGoAllDialog({
  threadIds,
  titles,
  onClose,
}: {
  threadIds: readonly string[];
  titles: readonly string[];
  onClose: () => void;
}) {
  const preview = useQuery({
    queryKey: ["reading", "let-go-all", ...threadIds],
    queryFn: () => doneModeRequest("reading", threadIds, true),
    staleTime: 0,
  });
  const items = preview.data?.items ?? [];
  const ready = items.filter((item) => !item.error);
  const archived = ready.filter((item) => (item.archived ?? 0) > 0).length;
  const provider = ready.find((item) => (item.archived ?? 0) > 0)?.provider ?? "your mail";
  return (
    <Dialog open onOpenChange={(open) => !open && onClose()}>
      <DialogContent
        className="max-w-lg grid-cols-[minmax(0,1fr)]"
        data-testid="reading-let-go-all"
      >
        <DialogHeader>
          <DialogTitle>Let go of {plural(threadIds.length, "item")}?</DialogTitle>
          <DialogDescription>
            They leave Newsletters. Anything on Read later stays there.
            {archived > 0
              ? ` ${plural(archived, "conversation")} no other mode holds will be archived in ${provider} too.`
              : ""}
          </DialogDescription>
        </DialogHeader>
        {preview.isLoading ? (
          <p className="inline-flex items-center gap-1.5 text-sm text-muted-foreground">
            <Loader2 className="size-3.5 animate-spin" /> Checking what this lets go of…
          </p>
        ) : preview.isError ? (
          <div role="alert" className="space-y-2 text-sm text-danger">
            <p>Preview failed: {preview.error.message}</p>
            <Button size="sm" variant="outline" onClick={() => void preview.refetch()}>
              Try again
            </Button>
          </div>
        ) : (
          <ul
            data-testid="let-go-all-preview"
            className="max-h-64 overflow-y-auto text-sm text-foreground/90"
          >
            {threadIds.map((id, index) => {
              const outcome = items.find((item) => item.thread_id === id);
              return (
                <li key={id} data-thread={id} className="truncate py-0.5">
                  {titles[index]}
                  {outcome?.error ? (
                    <span className="text-muted-foreground"> ({outcome.error})</span>
                  ) : null}
                </li>
              );
            })}
          </ul>
        )}
        <DialogFooter>
          <Button variant="outline" size="sm" onClick={onClose}>
            Cancel
          </Button>
          <Button
            size="sm"
            disabled={preview.isLoading || preview.isError || ready.length === 0}
            onClick={() => {
              onClose();
              void letGo(ready.map((item) => item.thread_id));
            }}
          >
            Let go of {plural(ready.length, "item")}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
