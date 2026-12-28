import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import {
  AlertTriangle,
  Clock,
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
import { ScheduledSends, useScheduledSends } from "./ScheduledSends";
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
import { formatDayTime, formatWhen } from "@/lib/format";
import { draftIntent, newMessageIntent, useComposeUi } from "@/features/compose/composeUiStore";
import { forgetNotSent, setNotSentPending } from "@/features/compose/session/notSent";
import { forgetAllUnsavedDraftCopies } from "@/features/compose/session/unsavedDraftText";
import { unfinishedNames } from "@/features/compose/session/unfinishedRecipients";
import { useHeldPending } from "@/hooks/useDelayedPending";
import { SINGLE_PANE_QUERY, useMediaQuery } from "@/hooks/useMediaQuery";

export function DraftsRoute() {
  const queryClient = useQueryClient();
  const drafts = useQuery({ queryKey: ["drafts"], queryFn: fetchDrafts });
  const draftsHeld = useHeldPending(drafts.isPending);
  const remove = useMutation({
    mutationFn: deleteDraft,
    onMutate: (draft) => setNotSentPending(draft.id, true),
    onSuccess: (_result, draft) => {
      forgetNotSent(draft.id);
      forgetAllUnsavedDraftCopies(draft.id);
      toast.success("Draft deleted");
      void queryClient.invalidateQueries({ queryKey: ["drafts"] });
    },
    onError: (error, draft) => {
      setNotSentPending(draft.id, false);
      toast.error("Couldn't delete the draft", { description: error.message });
    },
  });
  const retrySync = useMutation({
    mutationFn: (draftId: string) => retryDraftSync(draftId),
    onSuccess: () => {
      toast.success("Saved to your mail account");
      void queryClient.invalidateQueries({ queryKey: ["drafts"] });
    },
    onError: (error) => {
      toast.error("Couldn't save to your mail account", { description: error.message });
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
      toast.success("Kept one version");
      void queryClient.invalidateQueries({ queryKey: ["drafts"] });
    },
    onError: (error) => {
      toast.error("Couldn't choose that version", { description: error.message });
      void queryClient.invalidateQueries({ queryKey: ["drafts"] });
    },
  });

  const scheduled = new Set(useScheduledSends().data?.map((send) => send.draft_id));
  const rows = (drafts.data?.drafts ?? []).filter((draft) => !scheduled.has(draft.id));
  const { rowProps } = useLitRow(
    rows.map((draft) => draft.id),
    openDraft,
  );
  return (
    <Page
      title="Drafts"
      description="Messages you started. Open one to keep writing."
      primary={
        <Button
          variant="outline"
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
      <PageSection title="Not sent yet">
        {drafts.isPending || draftsHeld ? (
          <PageSkeleton rows={5} label="Loading drafts" />
        ) : drafts.isError ? (
          <PageError
            title="Couldn't load your drafts"
            error={drafts.error}
            onRetry={() => void drafts.refetch()}
          />
        ) : rows.length === 0 ? (
          <PageEmpty
            icon={FileText}
            title="No drafts"
            body="When you start a message and don’t send it, it waits here."
          />
        ) : (
          <ul data-testid="draft-list" aria-label="Drafts" className="-mx-2 min-w-0">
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
  const singlePane = useMediaQuery(SINGLE_PANE_QUERY);
  const actions = (
    <>
      {draft.sync_state === "failed" ? (
        <button
          type="button"
          disabled={syncBusy}
          onClick={onRetrySync}
          className="type-meta inline-flex h-7 items-center gap-1 px-1.5 text-signal hover:underline disabled:opacity-50"
        >
          <RefreshCw aria-hidden className="size-3.5" />
          <span>Save again</span>
        </button>
      ) : null}
      {draft.sync_state === "conflicted" ? (
        <>
          <button
            type="button"
            disabled={syncBusy}
            onClick={() => onResolveConflict(draft, "keep_local")}
            className="type-meta inline-flex h-7 items-center gap-1 px-1.5 text-signal hover:underline disabled:opacity-50"
          >
            <span>{draft.conflict?.remote_sent ? "Save as new draft" : "Keep this version"}</span>
          </button>
          <button
            type="button"
            disabled={syncBusy}
            onClick={() => setReviewedKeepRemote(draft)}
            className="type-meta inline-flex h-7 items-center gap-1 px-1.5 text-text-2 hover:underline disabled:opacity-50"
          >
            <span>
              {draft.conflict?.remote_deleted ? "Delete this version" : "Use the other version"}
            </span>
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
                  {reviewedRemoteDeleted ? "Delete this version?" : "Use the other version?"}
                </AlertDialogTitle>
                <AlertDialogDescription>
                  {reviewedRemoteSent
                    ? `“${reviewedSubject}” (to ${reviewedRecipients}) was sent from another mail app. Deleting removes the version here for good.`
                    : reviewedRemoteDeleted
                      ? `“${reviewedSubject}” (to ${reviewedRecipients}) was deleted in another mail app. Deleting removes the version here for good.`
                      : `“${reviewedSubject}” (to ${reviewedRecipients}) will be replaced with the version from your other mail app${
                          reviewedRemoteSubject ? ` (“${reviewedRemoteSubject}”)` : ""
                        }. The changes you made here will be lost.`}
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
                  {reviewedRemoteDeleted ? "Delete this version" : "Replace this version"}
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
            className="type-meta inline-flex h-7 items-center gap-1.5 px-1.5 text-danger hover:underline disabled:opacity-50"
          >
            <Trash2 aria-hidden className="size-3.5" />
            <span>Delete</span>
          </button>
        </AlertDialogTrigger>
        <AlertDialogContent yesNo>
          <AlertDialogHeader>
            <AlertDialogTitle>Delete this draft?</AlertDialogTitle>
            <AlertDialogDescription>“{subject}” will be deleted for good.</AlertDialogDescription>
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
  );
  return (
    <Row
      accountId={draft.account_id}
      {...rowProps}
      wrap="phone"
      lead={<FileText aria-hidden className="size-4 shrink-0 text-text-3" />}
      primary={subject}
      secondary={draft.recipients || unfinishedNames(draft.id) || "No recipients"}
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
            <span className="inline-flex items-center gap-1 text-signal">
              <Clock className="size-3.5" aria-hidden="true" />
              {formatDayTime(draft.send_at)}
            </span>
          ) : null}
          {draft.attachment_count > 0 ? (
            <span className="inline-flex items-center gap-1">
              <Paperclip className="size-3.5" />
              {draft.attachment_count}
            </span>
          ) : null}
        </>
      }
      time={
        <time dateTime={draft.updated_at} title={formatDayTime(draft.updated_at)}>
          {formatWhen(draft.updated_at)}
        </time>
      }
      verbs={singlePane ? undefined : actions}
      hint={
        singlePane && rowProps.lit ? (
          <div className="flex flex-wrap items-center gap-x-2 px-3">{actions}</div>
        ) : undefined
      }
    />
  );
}

function DraftSyncBadge({ draft }: { draft: DraftSummary }) {
  switch (draft.sync_state) {
    case "syncing":
      return (
        <span className="inline-flex items-center gap-1 text-text-3">
          <Loader2 className="size-3.5 animate-spin" aria-hidden="true" />
          saving
        </span>
      );
    case "failed":
      return (
        <span
          className="inline-flex items-center gap-1 text-danger"
          title={draft.sync_error ?? "Not saved to your mail account"}
        >
          <CloudOff className="size-3.5" aria-hidden="true" />
          not saved online
        </span>
      );
    case "conflicted":
      return (
        <span
          className="inline-flex items-center gap-1 text-cue"
          title={
            draft.conflict?.remote_sent
              ? "This draft was sent from another mail app while you edited it here."
              : draft.conflict?.remote_deleted
                ? "This draft was deleted in another mail app while you edited it here."
                : "This draft was changed here and in another mail app."
          }
        >
          <AlertTriangle className="size-3.5" aria-hidden="true" />
          two versions
        </span>
      );
    case "local_only":
      return (
        <span
          className="inline-flex items-center gap-1 text-text-3"
          title="Saved on this computer only"
        >
          <HardDrive className="size-3.5" aria-hidden="true" />
          <span className="max-sm:sr-only">on this computer</span>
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
