import { toast } from "sonner";

import { openMailDialog } from "@/features/mail-actions/mailDialogStore";
import { startBulkProgress } from "@/features/mail-actions/bulkProgress";
import { awaitJob } from "@/features/mail-actions/mailMutationJobs";
import { invalidateMailQueries } from "@/features/mail-actions/mailQueryInvalidation";
import {
  adoptToast,
  claimUndo,
  offerUndo,
  undoAll,
  undoDeadline,
} from "@/features/mail-actions/mailUndo";
import { soundFor } from "@/features/mail-actions/verbFeedback";
import { playSound } from "@/features/sound/player";
import { plural } from "@/lib/format";

import { commitSweep, type SweepPreview, type SweepScope } from "./api";

export async function runSweep(
  scope: SweepScope,
  preview: SweepPreview,
  senderLabel: string,
): Promise<boolean> {
  const claim = claimUndo();
  try {
    const token = preview.preview_token;
    if (!token) {
      claim.settle(null);
      toast.info(`Nothing to sweep from ${senderLabel}`);
      return true;
    }
    const swept = await commitSweep(scope, token);
    if (!swept.job) {
      claim.settle(null);
      toast.info(`Nothing left to sweep from ${senderLabel}`);
      return true;
    }
    const progress = startBulkProgress(
      `Archiving ${plural(swept.preview.count, "message")} from ${senderLabel}`,
      swept.preview.count,
    );
    const response = await awaitJob(swept.job.job_id, progress.report).finally(() => {
      const toastId = progress.finish();
      if (toastId) adoptToast(claim, toastId);
    });
    const archived = response.result?.succeeded ?? 0;
    const undoIds = response.result?.undo_ids ?? [];
    const reverse =
      undoIds.length > 0
        ? (expiresAt: number, toastId?: string) => undoAll(undoIds, expiresAt, false, toastId)
        : null;
    if (!response.ok) {
      const expiresAt = undoDeadline();
      const undo = reverse ? () => reverse(expiresAt) : null;
      claim.settle(undo);
      const error = response.result?.accounts?.[0]?.error ?? "The daemon stopped the sweep";
      toast.error(`Swept ${plural(archived, "message")} before it stopped`, {
        description: error,
        action: undo ? { label: "Undo", onClick: () => void undo() } : undefined,
      });
      return false;
    }
    const left = response.result?.skipped ?? 0;
    const leftNote =
      left > 0 ? `; ${plural(left, "message")} changed since the preview and stayed` : "";
    const sound = soundFor("sweep");
    if (archived > 0 && sound) playSound(sound);
    claim.settle(
      offerUndo(
        "sweep",
        `Archived ${plural(archived, "message")} from ${senderLabel}${leftNote}`,
        `sweep-${swept.job.job_id}`,
        reverse,
        claim.run,
      ),
    );
    return true;
  } catch (caught) {
    claim.settle(null);
    if (caught instanceof Error && /preview again/i.test(caught.message)) {
      toast.error("That preview has expired", {
        description: "Nothing was archived. Preview again to see what the sweep covers now.",
        action: {
          label: "Preview again",
          onClick: () => openMailDialog({ kind: "sweep", scope, senderLabel }),
        },
      });
      return false;
    }
    toast.error(`Couldn't sweep ${senderLabel}`, {
      description: caught instanceof Error ? caught.message : String(caught),
    });
    return false;
  } finally {
    await invalidateMailQueries().catch(() => undefined);
  }
}
