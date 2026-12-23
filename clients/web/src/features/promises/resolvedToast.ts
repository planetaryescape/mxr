import { createElement } from "react";
import { toast } from "sonner";

import { UNDO_TOAST_DURATION_MS, UndoLabel } from "@/components/ui/sonner";
import { errorMessage } from "@/features/compose/session/composeDraft";
import { reopenCommitment } from "@/features/mailbox/api";
import { useUndo } from "@/state/undoStore";

export function showResolvedToast(
  title: string,
  commitmentId: string,
  onReopened: () => void | Promise<void>,
): void {
  const undo = async (): Promise<boolean> => {
    useUndo.getState().retireUndo(undo);
    try {
      await reopenCommitment(commitmentId);
    } catch (error) {
      toast.error("Couldn't reopen it", { description: errorMessage(error) });
      return false;
    }
    await onReopened();
    toast.success("Reopened");
    return true;
  };
  useUndo.getState().recordUndo(undo);
  toast.success(title, {
    duration: UNDO_TOAST_DURATION_MS,
    action: { label: createElement(UndoLabel), onClick: () => void undo() },
  });
}
