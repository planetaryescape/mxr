import { toast } from "sonner";
import { create } from "zustand";

import { mxr } from "@/api/client";
import type { components } from "@/api/generated";
import { announceChangeFailure } from "@/features/mail-actions/changeFailure";
import { invalidateMailQueries } from "@/features/mail-actions/mailQueryInvalidation";
import { claimUndo, offerUndo, performUndo } from "@/features/mail-actions/mailUndo";
import { soundFor, VERB_FEEDBACK } from "@/features/mail-actions/verbFeedback";
import { playSound } from "@/features/sound/player";
import { refuseWhileDaemonDown } from "@/lib/daemonAvailability";
import { plural } from "@/lib/format";
import { useSelection } from "@/state/selectionStore";

import type { DeskRow } from "./api";

type Schemas = components["schemas"];
export type DeskDoneItem = Schemas["DeskDoneItemData"];

interface DeskDoneState {
  hidden: ReadonlySet<string>;
  hide: (threadIds: string[]) => void;
  show: (threadIds: string[]) => void;
}

export const useDeskDone = create<DeskDoneState>((set) => ({
  hidden: new Set(),
  hide: (threadIds) => set((s) => ({ hidden: new Set([...s.hidden, ...threadIds]) })),
  show: (threadIds) =>
    set((s) =>
      threadIds.some((id) => s.hidden.has(id))
        ? { hidden: new Set([...s.hidden].filter((id) => !threadIds.includes(id))) }
        : s,
    ),
}));

export function deskDoneItem(row: DeskRow): DeskDoneItem {
  return {
    thread_id: row.thread_id,
    lane: row.lane,
    ...(row.commitment_id ? { commitment_id: row.commitment_id } : {}),
  };
}

export interface DeskDoneOptions {
  name?: string;
  onUndone?: () => void;
}

export async function markDeskDone(
  items: readonly DeskDoneItem[],
  options: DeskDoneOptions = {},
): Promise<boolean> {
  const unique = [...new Map(items.map((item) => [item.thread_id, item])).values()];
  if (unique.length === 0 || refuseWhileDaemonDown("mark it done")) return false;
  const threadIds = unique.map((item) => item.thread_id);
  useDeskDone.getState().hide(threadIds);
  if (useSelection.getState().ids.size > 0) useSelection.getState().clear();
  const claim = claimUndo({ about: { threadIds } });
  try {
    const result = await mxr().post("/api/v1/mail/desk/done", {
      body: { items: unique },
    });
    const failed = result.items.filter((item) => item.error);
    const done = result.items.length - failed.length;
    const mutationId = result.mutation_id;
    const reverse = mutationId
      ? async (expiresAt: number, toastId?: string) => {
          const undone = await performUndo(mutationId, expiresAt, toastId);
          if (undone) options.onUndone?.();
          return undone;
        }
      : null;
    if (done > 0) {
      const sound = soundFor("desk-done");
      if (sound) playSound(sound);
      const past = VERB_FEEDBACK["desk-done"].pastTense;
      claim.settle(
        offerUndo(
          "desk-done",
          done === 1
            ? options.name
              ? `${past}: ${options.name}`
              : past
            : `${past} with ${plural(done, "conversation")}`,
          `desk-done-${mutationId ?? threadIds.join(",")}`,
          reverse,
          claim.run,
          mutationId ?? undefined,
        ),
      );
      if (result.undo_unavailable) toast.warning("Done, but its undo couldn't be saved");
    } else {
      claim.settle(null);
    }
    if (failed.length > 0) {
      toast.error(`Couldn't put ${plural(failed.length, "conversation")} away`, {
        description: failed[0]?.error ?? undefined,
      });
    }
    await invalidateMailQueries().catch(() => undefined);
    return failed.length === 0;
  } catch (error) {
    claim.settle(null);
    announceChangeFailure("Couldn't mark it done", error);
    void invalidateMailQueries().catch(() => undefined);
    return false;
  } finally {
    useDeskDone.getState().show(threadIds);
  }
}
