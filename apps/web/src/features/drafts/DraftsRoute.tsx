import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import {
  AlertTriangle,
  Clock,
  Cloud,
  CloudOff,
  FileText,
  HardDrive,
  Loader2,
  Paperclip,
  Plus,
  RefreshCw,
  Trash2,
} from "lucide-react";
import { useState, type MouseEvent } from "react";
import { toast } from "sonner";

import {
  deleteDraft,
  fetchDrafts,
  resolveDraftConflict,
  retryDraftSync,
  type DraftConflictResolution,
  type DraftSummary,
} from "./api";
import { OrphanedDrafts } from "./OrphanedDrafts";
import { ScheduledSends } from "./ScheduledSends";
import { Page, PageSection } from "@/components/Page";
import { PageEmpty, PageError, PageSkeleton } from "@/components/PageParts";
import { Row } from "@/components/Row";
import { useLitRow, type LitRowProps } from "@/components/useLitRow";
import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
  AlertDialogTrigger,
} from "@/components/ui/alert-dialog";
import { Button } from "@/components/ui/button";
import { formatLongDate } from "@/lib/format";
import { draftIntent, newMessageIntent, useComposeUi } from "@/features/compose/composeUiStore";
import { useHeldPending } from "@/hooks/useDelayedPending";

export function DraftsRoute() {
  const queryClient = useQueryClient();
  const drafts = useQuery({ queryKey: ["drafts"], queryFn: fetchDrafts });
  const draftsHeld = useHeldPending(drafts.isPending);
  const remove = useMutation({
    mutationFn: deleteDraft,
    onSuccess: () => {
      toast.success("Draft deleted");
      void queryClient.invalidateQueries({ queryKey: ["drafts"] });
    },
    onError: (error) => toast.error("Delete failed", { description: error.message }),
  });
  const retrySync = useMutation({
    mutationFn: (draftId: string) => retryDraftSync(draftId),
    onSuccess: () => {
      toast.success("Draft synced");
      void queryClient.invalidateQueries({ queryKey: ["drafts"] });
    },
    onError: (error) => {
      toast.error("Draft sync failed", { description: error.message });
      void queryClient.invalidateQueries({ queryKey: ["drafts"] });
    },
  });
  const resolveConflict = useMutation({
    mutationFn: ({
      draft,
      resolution,
    }: {
      draft: DraftSummary;
      resolution: DraftConflictResolution;
    }) => resolveDraftConflict(draft.id, resolution, draft.revision),
    onSuccess: () => {
      toast.success("Draft conflict resolved");
      void queryClient.invalidateQueries({ queryKey: ["drafts"] });
    },
    onError: (error) => {
      toast.error("Could not resolve conflict", { description: error.message });
      void queryClient.invalidateQueries({ queryKey: ["drafts"] });
    },
  });

  const rows = drafts.data?.drafts ?? [];
  const { rowProps } = useLitRow(
    rows.map((draft) => draft.id),
    openDraft,
  );
  return (
    <Page
      title="Drafts"
      description="Drafts saved in mxr. Open one to keep writing."
      primary={
        <Button
          size="sm"
          onClick={() => useComposeUi.getState().openCompose(newMessageIntent(), "overlay")}
        >
          <Plus className="size-3" />
          New draft
        </Button>
      }
    >
      <ScheduledSends />
      <OrphanedDrafts />
      <PageSection title="Drafts">
        {drafts.isPending || draftsHeld ? (
          <PageSkeleton rows={5} label="Loading drafts" />
        ) : drafts.isError ? (
          <PageError
            title="Drafts unavailable"
            error={drafts.error}
            onRetry={() => void drafts.refetch()}
          />
        ) : rows.length === 0 ? (
          <PageEmpty
            title="No saved drafts"
            body="A message you start and don’t send waits here."
          />
        ) : (
          <ul data-testid="draft-list" aria-label="Drafts">
            {rows.map((draft) => (
              <DraftRow
                key={draft.id}
                draft={draft}
                deleting={remove.isPending}
                syncBusy={retrySync.isPending || resolveConflict.isPending}
                onDelete={() => remove.mutate(draft)}
                onRetrySync={() => retrySync.mutate(draft.id)}
                onResolveConflict={(targetDraft, resolution) =>
                  resolveConflict.mutate({ draft: targetDraft, resolution })
                }
                rowProps={rowProps(draft.id)}
              />
            ))}
          </ul>
        )}
      </PageSection>
    </Page>
  );
}

function DraftRow({
  draft,
  deleting,
  syncBusy,
  onDelete,
  onRetrySync,
  onResolveConflict,
  rowProps,
}: {
  draft: DraftSummary;
  deleting: boolean;
  syncBusy: boolean;
  onDelete: () => void;
  onRetrySync: () => void;
  onResolveConflict: (draft: DraftSummary, resolution: DraftConflictResolution) => void;
  rowProps: LitRowProps;
}) {
  const [reviewedKeepRemote, setReviewedKeepRemote] = useState<DraftSummary | null>(null);
  const subject = draft.subject.trim() || "(no subject)";
  const reviewedSubject = reviewedKeepRemote?.subject.trim() || "(no subject)";
  const reviewedRecipients = reviewedKeepRemote?.recipients || "No recipients";
  const reviewedRemoteDeleted = Boolean(reviewedKeepRemote?.conflict?.remote_deleted);
  const reviewedRemoteSent = Boolean(reviewedKeepRemote?.conflict?.remote_sent);
  const reviewedRemoteSubject = reviewedKeepRemote?.conflict?.subject?.trim();
  return (
    <Row
      accountId={draft.account_id}
      {...rowProps}
      lead={<FileText aria-hidden className="size-4 text-text-3" />}
      primary={subject}
      secondary={draft.recipients || "No recipients"}
      renderMain={(content, className) => (
        <Link
          to="/compose/$draftId"
          params={{ draftId: draft.id }}
          onClick={(event: MouseEvent<HTMLAnchorElement>) => openDraftInPlace(event, draft.id)}
          className={className}
        >
          {content}
        </Link>
      )}
      trail={
        <>
          <DraftSyncBadge draft={draft} />
          {draft.send_at ? (
            <span
              className="inline-flex items-center gap-1 text-signal"
              title={formatLongDate(draft.send_at)}
            >
              <Clock className="size-3.5" aria-hidden="true" />
              scheduled
            </span>
          ) : null}
          {draft.content_kind === "html" ? <span>HTML</span> : null}
          {draft.attachment_count > 0 ? (
            <span className="inline-flex items-center gap-1">
              <Paperclip className="size-3.5" />
              {draft.attachment_count}
            </span>
          ) : null}
        </>
      }
      time={
        <time dateTime={draft.updated_at} title={draft.updated_at_full}>
          {draft.updated_at_relative}
        </time>
      }
      verbs={
        <>
          {draft.sync_state === "failed" ? (
            <button
              type="button"
              disabled={syncBusy}
              onClick={onRetrySync}
              className="inline-flex h-7 items-center gap-1 px-1.5 text-signal hover:underline disabled:opacity-50"
            >
              <RefreshCw aria-hidden className="size-3.5" />
              <span>Retry sync</span>
            </button>
          ) : null}
          {draft.sync_state === "conflicted" ? (
            <>
              <button
                type="button"
                disabled={syncBusy}
                onClick={() => onResolveConflict(draft, "keep_local")}
                className="inline-flex h-7 items-center gap-1 px-1.5 text-signal hover:underline disabled:opacity-50"
              >
                <span>{draft.conflict?.remote_sent ? "Save as new draft" : "Keep local"}</span>
              </button>
              <button
                type="button"
                disabled={syncBusy}
                onClick={() => setReviewedKeepRemote(draft)}
                className="inline-flex h-7 items-center gap-1 px-1.5 text-text-2 hover:underline disabled:opacity-50"
              >
                <span>{draft.conflict?.remote_deleted ? "Discard local" : "Keep remote"}</span>
              </button>
              <AlertDialog
                open={reviewedKeepRemote !== null}
                onOpenChange={(open) => {
                  if (!open) setReviewedKeepRemote(null);
                }}
              >
                <AlertDialogContent yesNo>
                  <AlertDialogHeader>
                    <AlertDialogTitle>
                      {reviewedRemoteDeleted
                        ? "Discard local draft?"
                        : "Replace local draft with remote version?"}
                    </AlertDialogTitle>
                    <AlertDialogDescription>
                      {reviewedRemoteSent
                        ? `“${reviewedSubject}” (to ${reviewedRecipients}, revision ${reviewedKeepRemote?.revision ?? 0}) was sent from another mail client. Discarding removes this local draft revision permanently.`
                        : reviewedRemoteDeleted
                          ? `“${reviewedSubject}” (to ${reviewedRecipients}, revision ${reviewedKeepRemote?.revision ?? 0}) was deleted on the mail server. Discarding removes this local draft revision permanently.`
                          : `“${reviewedSubject}” (to ${reviewedRecipients}, revision ${reviewedKeepRemote?.revision ?? 0}) will be replaced with the remote draft${
                              reviewedRemoteSubject ? ` (“${reviewedRemoteSubject}”)` : ""
                            }. Local edits in this revision will be overwritten.`}
                    </AlertDialogDescription>
                  </AlertDialogHeader>
                  <AlertDialogFooter>
                    <AlertDialogCancel>Cancel</AlertDialogCancel>
                    <AlertDialogAction
                      variant="destructive"
                      onClick={() => {
                        if (!reviewedKeepRemote) return;
                        const target = reviewedKeepRemote;
                        setReviewedKeepRemote(null);
                        onResolveConflict(target, "keep_remote");
                      }}
                    >
                      {reviewedRemoteDeleted ? "Discard local draft" : "Replace with remote"}
                    </AlertDialogAction>
                  </AlertDialogFooter>
                </AlertDialogContent>
              </AlertDialog>
            </>
          ) : null}
          <AlertDialog>
            <AlertDialogTrigger asChild>
              <button
                type="button"
                disabled={deleting}
                aria-label={`Delete draft ${subject}`}
                className="inline-flex h-7 items-center gap-1.5 px-1.5 text-danger hover:text-danger disabled:opacity-50"
              >
                <Trash2 aria-hidden className="size-3.5" />
                <span className="hidden sm:inline">Delete</span>
              </button>
            </AlertDialogTrigger>
            <AlertDialogContent yesNo>
              <AlertDialogHeader>
                <AlertDialogTitle>Delete this draft?</AlertDialogTitle>
                <AlertDialogDescription>
                  “{subject}” will be permanently removed from mxr’s local draft store.
                </AlertDialogDescription>
              </AlertDialogHeader>
              <AlertDialogFooter>
                <AlertDialogCancel>Cancel</AlertDialogCancel>
                <AlertDialogAction variant="destructive" onClick={onDelete}>
                  Delete draft
                </AlertDialogAction>
              </AlertDialogFooter>
            </AlertDialogContent>
          </AlertDialog>
        </>
      }
    />
  );
}

function DraftSyncBadge({ draft }: { draft: DraftSummary }) {
  switch (draft.sync_state) {
    case "synced":
      return (
        <span
          className="inline-flex items-center gap-1 text-text-3"
          title={
            draft.last_synced_at
              ? `Synced ${formatLongDate(draft.last_synced_at)}`
              : "Synced to provider"
          }
        >
          <Cloud className="size-3.5" aria-hidden="true" />
          synced
        </span>
      );
    case "syncing":
      return (
        <span className="inline-flex items-center gap-1 text-text-3">
          <Loader2 className="size-3.5 animate-spin" aria-hidden="true" />
          syncing
        </span>
      );
    case "failed":
      return (
        <span
          className="inline-flex items-center gap-1 text-danger"
          title={draft.sync_error ?? "Sync failed"}
        >
          <CloudOff className="size-3.5" aria-hidden="true" />
          sync failed
        </span>
      );
    case "conflicted":
      return (
        <span
          className="inline-flex items-center gap-1 text-warning"
          title={
            draft.conflict?.remote_sent
              ? "This draft was sent from another client while you edited it locally."
              : draft.conflict?.remote_deleted
                ? "This draft was deleted on the mail server while you edited it locally."
                : "Both mxr and another mail client edited this draft."
          }
        >
          <AlertTriangle className="size-3.5" aria-hidden="true" />
          conflict
        </span>
      );
    case "local_only":
      return (
        <span
          className="inline-flex items-center gap-1 text-text-3"
          title="Saved only on this machine"
        >
          <HardDrive className="size-3.5" aria-hidden="true" />
          local only
        </span>
      );
    default:
      return null;
  }
}

function openDraftInPlace(event: MouseEvent<HTMLAnchorElement>, draftId: string) {
  if (event.button !== 0 || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) {
    return;
  }
  event.preventDefault();
  openDraft(draftId);
}

function openDraft(draftId: string) {
  useComposeUi.getState().openCompose(draftIntent(draftId), "overlay");
}
