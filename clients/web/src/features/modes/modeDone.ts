import { toast } from "sonner";
import { create } from "zustand";

import { mxr } from "@/api/client";
import type { components } from "@/api/generated";
import { announceChangeFailure } from "@/features/mail-actions/changeFailure";
import { invalidateMailQueries, isMailList } from "@/features/mail-actions/mailQueryInvalidation";
import {
  announcePending,
  claimUndo,
  offerUndo,
  performUndo,
  registerUndo,
} from "@/features/mail-actions/mailUndo";
import type { UndoNotice } from "@/features/mail-actions/undoNotice";
import { soundFor } from "@/features/mail-actions/verbFeedback";
import { playSound } from "@/features/sound/player";
import { refuseWhileDaemonDown } from "@/lib/daemonAvailability";
import { plural } from "@/lib/format";
import { foldsFor, type LeaveVia } from "@/lib/leaving";
import { listsLoaded } from "@/lib/listsLoaded";
import { getActiveQueryClient } from "@/lib/queryClient";

import type { ModeKind } from "./membership";
import { MESSAGES_KEY } from "@/features/messages/api";

type Schemas = components["schemas"];
export type ModeDoneOutcome = Schemas["ModeDoneOutcomeData"];

export type DoneMode = Exclude<ModeKind, "archive">;

export type HiddenByMode = Record<DoneMode, ReadonlySet<string>>;

export const NONE_HIDDEN: HiddenByMode = {
  messages: new Set(),
  todo: new Set(),
  updates: new Set(),
  reading: new Set(),
};

interface ModeDoneState {
  hidden: HiddenByMode;
  folding: HiddenByMode;
  hide: (mode: DoneMode, threadIds: readonly string[]) => void;
  show: (mode: DoneMode, threadIds: readonly string[]) => void;
  fold: (mode: DoneMode, threadIds: readonly string[]) => void;
  settle: (mode: DoneMode, threadIds: readonly string[]) => void;
}

export const useModeDone = create<ModeDoneState>((set) => ({
  hidden: NONE_HIDDEN,
  folding: NONE_HIDDEN,
  fold: (mode, threadIds) =>
    set((s) => ({
      folding: { ...s.folding, [mode]: new Set([...s.folding[mode], ...threadIds]) },
    })),
  settle: (mode, threadIds) =>
    set((s) =>
      threadIds.some((id) => s.folding[mode].has(id))
        ? {
            folding: {
              ...s.folding,
              [mode]: new Set([...s.folding[mode]].filter((id) => !threadIds.includes(id))),
            },
          }
        : s,
    ),
  hide: (mode, threadIds) =>
    set((s) => ({
      hidden: { ...s.hidden, [mode]: new Set([...s.hidden[mode], ...threadIds]) },
    })),
  show: (mode, threadIds) =>
    set((s) =>
      threadIds.some((id) => s.hidden[mode].has(id))
        ? {
            hidden: {
              ...s.hidden,
              [mode]: new Set([...s.hidden[mode]].filter((id) => !threadIds.includes(id))),
            },
          }
        : s,
    ),
}));

export interface DoneScope {
  todoIds?: readonly string[];
  sender?: { account_id: string; sender_email: string };
}

export function doneModeRequest(
  mode: DoneMode,
  threadIds: readonly string[],
  dryRun: boolean,
  scope: DoneScope = {},
) {
  return mxr().post("/api/v1/mail/modes/{mode}/done", {
    params: { path: { mode } },
    body: {
      thread_ids: [...threadIds],
      dry_run: dryRun,
      ...(scope.todoIds?.length ? { todo_ids: [...scope.todoIds] } : {}),
      ...(scope.sender ? { sender: scope.sender } : {}),
    },
  });
}

const afterFirstSentence = (copy: string) =>
  copy
    .split(/(?<=\.)\s+/)
    .slice(1)
    .join(" ");

export function doneTitle(count: number, name?: string): string {
  return name ? `Done: ${name}` : `Done with ${plural(count, "conversation")}`;
}

export function doneNotice(done: readonly ModeDoneOutcome[], name?: string): UndoNotice {
  const [first] = done;
  const same = done.every((item) => item.copy === first?.copy);
  return {
    title: doneTitle(done.length, done.length === 1 ? name : undefined),
    detail: (first && same && afterFirstSentence(first.copy)) || undefined,
  };
}

export interface ModeDoneOptions extends DoneScope {
  onUndone?: () => void;
  via?: LeaveVia;
  name?: string;
  message?: (done: readonly ModeDoneOutcome[]) => UndoNotice;
}

const pendingTodoIds = new Set<string>();
const pendingThreads = new Map<string, number>();

export async function markModeDone(
  mode: DoneMode,
  threadIds: readonly string[],
  options: ModeDoneOptions = {},
): Promise<boolean> {
  const unique = [...new Set(threadIds)];
  if ((unique.length === 0 && !options.sender) || refuseWhileDaemonDown("mark it done")) {
    return false;
  }
  const inFlight = useModeDone.getState().hidden[mode];
  if (!options.todoIds?.length && unique.length > 0 && unique.every((id) => inFlight.has(id))) {
    return false;
  }
  const todoIds = options.todoIds?.length
    ? [...new Set(options.todoIds)].filter((id) => !pendingTodoIds.has(id))
    : undefined;
  if (todoIds?.length === 0) return false;
  todoIds?.forEach((id) => pendingTodoIds.add(id));
  for (const id of unique) {
    const key = `${mode}:${id}`;
    pendingThreads.set(key, (pendingThreads.get(key) ?? 0) + 1);
  }
  useModeDone.getState().hide(mode, unique);
  if (options.via && foldsFor(options.via)) useModeDone.getState().fold(mode, unique);
  const claim = claimUndo({ about: options.sender ? undefined : { threadIds: unique } });
  announcePending("mode-done", doneTitle(Math.max(1, unique.length), options.name), claim);
  try {
    const result = await doneModeRequest(
      mode,
      unique,
      false,
      todoIds ? { ...options, todoIds } : options,
    );
    const failed = result.items.filter((item) => item.error);
    const done = result.items.filter((item) => !item.error);
    const mutationId = result.mutation_id ?? null;
    const reverse = mutationId
      ? async (expiresAt: number, toastId?: string) => {
          const undone = await performUndo(mutationId, expiresAt, toastId);
          await refreshModes();
          if (undone) options.onUndone?.();
          return undone;
        }
      : null;
    const partialUndo =
      done.length === 0 && reverse
        ? registerUndo(reverse, { claim: claim.run, mutationId: mutationId ?? undefined })
        : null;
    if (done.length > 0) {
      const sound = soundFor("mode-done");
      if (sound) playSound(sound);
      claim.settle(
        offerUndo(
          "mode-done",
          options.message?.(done) ?? doneNotice(done, options.name),
          `mode-done-${mutationId ?? `${mode}-${unique.join(",")}`}`,
          reverse,
          claim.run,
          mutationId ?? undefined,
        ),
      );
      if (result.undo_unavailable) toast.warning("Done, but its undo couldn't be saved");
    } else {
      claim.settle(partialUndo);
    }
    if (failed.length > 0) {
      toast.error(`Couldn't mark ${plural(failed.length, "conversation")} done`, {
        description: failed[0]?.error ?? undefined,
        action: partialUndo ? { label: "Undo", onClick: () => void partialUndo() } : undefined,
      });
    }
    await refreshModes();
    return failed.length === 0;
  } catch (error) {
    claim.settle(null);
    announceChangeFailure("Couldn't mark it done", error);
    void refreshModes();
    return false;
  } finally {
    todoIds?.forEach((id) => pendingTodoIds.delete(id));
    const settled = unique.filter((id) => {
      const key = `${mode}:${id}`;
      const remaining = (pendingThreads.get(key) ?? 1) - 1;
      if (remaining > 0) {
        pendingThreads.set(key, remaining);
        return false;
      }
      pendingThreads.delete(key);
      return true;
    });
    useModeDone.getState().show(mode, settled);
    useModeDone.getState().settle(mode, settled);
  }
}

export async function refreshModes(): Promise<void> {
  const qc = getActiveQueryClient();
  await Promise.all([
    invalidateMailQueries(qc).catch(() => undefined),
    qc?.invalidateQueries({ queryKey: ["rail"] }).catch(() => undefined),
    qc?.invalidateQueries({ queryKey: MESSAGES_KEY }).catch(() => undefined),
  ]);
  await listsLoaded({ predicate: isMailList });
}
