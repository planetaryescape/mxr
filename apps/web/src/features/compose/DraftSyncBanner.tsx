import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { AlertTriangle, CloudOff, RefreshCw } from "lucide-react";
import { useState } from "react";
import { toast } from "sonner";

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
  fetchDraftSyncStatus,
  resolveDraftConflict,
  retryDraftSync,
  type DraftConflictResolution,
  type DraftConflictSnapshot,
} from "@/features/drafts/api";

export function DraftSyncBanner({
  draftId,
  revision,
  onResolvedRemote,
}: {
  draftId: string;
  revision?: number | null;
  onResolvedRemote: (outcome: { deleted: boolean }) => void;
}) {
  const queryClient = useQueryClient();
  const [reviewedKeepRemote, setReviewedKeepRemote] = useState<{
    revision: number | null | undefined;
    conflict: DraftConflictSnapshot | null | undefined;
  } | null>(null);
  const statusQuery = useQuery({
    queryKey: ["draft-sync-status", draftId],
    queryFn: () => fetchDraftSyncStatus(draftId),
    retry: false,
  });

  const retry = useMutation({
    mutationFn: () => retryDraftSync(draftId),
    onSuccess: () => {
      toast.success("Draft synced");
      void queryClient.invalidateQueries({ queryKey: ["draft-sync-status", draftId] });
      void queryClient.invalidateQueries({ queryKey: ["drafts"] });
    },
    onError: (error) => {
      toast.error("Draft sync failed", { description: error.message });
      void queryClient.invalidateQueries({ queryKey: ["draft-sync-status", draftId] });
    },
  });

  const resolve = useMutation({
    mutationFn: ({
      resolution,
      expectedRevision,
    }: {
      resolution: DraftConflictResolution;
      expectedRevision?: number | null;
      remoteDeleted?: boolean;
    }) => resolveDraftConflict(draftId, resolution, expectedRevision),
    onSuccess: (_data, variables) => {
      const deleted = variables.resolution === "keep_remote" && Boolean(variables.remoteDeleted);
      toast.success(deleted ? "Local draft discarded" : "Draft conflict resolved");
      void queryClient.invalidateQueries({ queryKey: ["draft-sync-status", draftId] });
      void queryClient.invalidateQueries({ queryKey: ["drafts"] });
      if (variables.resolution === "keep_remote") {
        onResolvedRemote({ deleted });
      }
    },
    onError: (error) => {
      toast.error("Could not resolve conflict", { description: error.message });
      void queryClient.invalidateQueries({ queryKey: ["draft-sync-status", draftId] });
    },
  });

  const info = statusQuery.data;
  if (!info) return null;

  if (info.state === "failed") {
    return (
      <div
        role="status"
        className="shrink-0 border-b border-destructive/30 bg-destructive/5 px-5 py-2 text-xs"
      >
        <div className="mx-auto flex max-w-[860px] flex-wrap items-center justify-between gap-2">
          <span className="flex min-w-0 items-center gap-2 text-destructive">
            <CloudOff className="size-3.5 shrink-0" aria-hidden="true" />
            <span className="truncate">
              Saved locally. Provider sync failed{info.sync_error ? `: ${info.sync_error}` : "."}
            </span>
          </span>
          <Button
            type="button"
            variant="outline"
            size="xs"
            disabled={retry.isPending}
            onClick={() => retry.mutate()}
            className="gap-1"
          >
            <RefreshCw className="size-3" aria-hidden="true" />
            Retry sync
          </Button>
        </div>
      </div>
    );
  }

  if (info.state === "conflicted") {
    const conflict = info.conflict;
    const message = conflict?.remote_sent
      ? "This draft was already sent from another mail client while you edited it locally."
      : conflict?.remote_deleted
        ? "This draft was deleted on the mail server while you edited it locally."
        : `Both mxr and another mail client edited this draft${
            conflict?.subject ? ` (remote subject: "${conflict.subject}")` : ""
          }.`;
    return (
      <div
        role="alert"
        className="shrink-0 border-b border-warning/40 bg-warning/10 px-5 py-2 text-xs"
      >
        <div className="mx-auto flex max-w-[860px] flex-wrap items-center justify-between gap-2">
          <span className="flex min-w-0 items-center gap-2 text-foreground">
            <AlertTriangle className="size-3.5 shrink-0 text-warning" aria-hidden="true" />
            <span>{message}</span>
          </span>
          <div className="flex shrink-0 items-center gap-2">
            <Button
              type="button"
              variant="outline"
              size="xs"
              disabled={resolve.isPending}
              onClick={() =>
                resolve.mutate({ resolution: "keep_local", expectedRevision: revision })
              }
            >
              {conflict?.remote_sent ? "Save as new draft" : "Keep local"}
            </Button>
            <Button
              type="button"
              variant="ghost"
              size="xs"
              disabled={resolve.isPending}
              onClick={() => setReviewedKeepRemote({ revision, conflict })}
            >
              {conflict?.remote_deleted ? "Discard local" : "Keep remote"}
            </Button>
            <AlertDialog
              open={reviewedKeepRemote !== null}
              onOpenChange={(open) => {
                if (!open) setReviewedKeepRemote(null);
              }}
            >
              <AlertDialogContent yesNo>
                <AlertDialogHeader>
                  <AlertDialogTitle>
                    {reviewedKeepRemote?.conflict?.remote_deleted
                      ? "Discard local draft?"
                      : "Replace local draft with remote version?"}
                  </AlertDialogTitle>
                  <AlertDialogDescription>
                    {reviewedKeepRemote?.conflict?.remote_sent
                      ? `This draft (revision ${reviewedKeepRemote.revision ?? 0}) was sent from another mail client. Discarding removes this local draft revision permanently.`
                      : reviewedKeepRemote?.conflict?.remote_deleted
                        ? `This draft (revision ${reviewedKeepRemote.revision ?? 0}) was deleted on the mail server. Discarding removes this local draft revision permanently.`
                        : `Local edits in revision ${reviewedKeepRemote?.revision ?? 0} will be replaced with the remote draft${
                            reviewedKeepRemote?.conflict?.subject?.trim()
                              ? ` (“${reviewedKeepRemote.conflict.subject.trim()}”)`
                              : ""
                          }.`}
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
                      resolve.mutate({
                        resolution: "keep_remote",
                        expectedRevision: target.revision,
                        remoteDeleted: Boolean(target.conflict?.remote_deleted),
                      });
                    }}
                  >
                    {reviewedKeepRemote?.conflict?.remote_deleted
                      ? "Discard local draft"
                      : "Replace with remote"}
                  </AlertDialogAction>
                </AlertDialogFooter>
              </AlertDialogContent>
            </AlertDialog>
          </div>
        </div>
      </div>
    );
  }

  return null;
}
