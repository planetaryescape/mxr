import { toast } from "sonner";
import { create } from "zustand";

import { openMailDialog } from "@/features/mail-actions/mailDialogStore";
import {
  announcePending,
  claimUndo,
  offerUndo,
  sayUndone,
  performUndo,
} from "@/features/mail-actions/mailUndo";
import { soundFor } from "@/features/mail-actions/verbFeedback";
import { refreshModes } from "@/features/modes/modeDone";
import { NOW_KEY } from "@/features/now/api";
import { pinMessages } from "@/features/places/api";
import { playSound } from "@/features/sound/player";
import { makeTodo } from "@/features/todo/todoVerbs";
import { refuseWhileDaemonDown } from "@/lib/daemonAvailability";
import { foldsFor } from "@/lib/leaving";
import { listsLoaded } from "@/lib/listsLoaded";
import { getActiveQueryClient } from "@/lib/queryClient";

import {
  letGoRequest,
  setSourceRequest,
  UPDATES_KEY,
  type LetGoInput,
  type UpdateLine,
  type UpdatesDigest,
  type UpdateSetting,
  type UpdatesLetGo,
} from "./api";
import {
  displaySourceName,
  letGoAllTitle,
  letGoTitle,
  tuneToast,
  type Refusal,
} from "./digestView";

interface UpdatesHiddenState {
  leaving: ReadonlySet<string>;
  hidden: ReadonlySet<string>;
  letGo: ReadonlyMap<string, number>;
  leave: (ids: readonly string[]) => void;
  hide: (ids: readonly string[]) => void;
  show: (ids: readonly string[]) => void;
  count: (id: string, notices: number) => void;
}

const without = (set: ReadonlySet<string>, ids: readonly string[]) =>
  new Set([...set].filter((id) => !ids.includes(id)));

export const useUpdatesHidden = create<UpdatesHiddenState>((set) => ({
  leaving: new Set(),
  hidden: new Set(),
  letGo: new Map(),
  leave: (ids) => set((s) => ({ leaving: new Set([...s.leaving, ...ids]) })),
  hide: (ids) =>
    set((s) => ({ leaving: without(s.leaving, ids), hidden: new Set([...s.hidden, ...ids]) })),
  show: (ids) =>
    set((s) =>
      ids.some((id) => s.hidden.has(id) || s.leaving.has(id))
        ? {
            leaving: without(s.leaving, ids),
            hidden: without(s.hidden, ids),
            letGo: new Map([...s.letGo].filter(([id]) => !ids.includes(id))),
          }
        : s,
    ),
  count: (id, notices) => set((s) => ({ letGo: new Map([...s.letGo, [id, notices]]) })),
}));

function startLeaving(ids: readonly string[]): void {
  const store = useUpdatesHidden.getState();
  if (foldsFor("pointer")) store.leave(ids);
  else store.hide(ids);
}

export async function refreshUpdates(): Promise<void> {
  const qc = getActiveQueryClient();
  await Promise.all([
    qc?.invalidateQueries({ queryKey: UPDATES_KEY }).catch(() => undefined),
    qc?.invalidateQueries({ queryKey: NOW_KEY }).catch(() => undefined),
    qc?.invalidateQueries({ queryKey: ["mode-guide"] }).catch(() => undefined),
    refreshModes(),
  ]);
  await listsLoaded({ queryKey: UPDATES_KEY });
}

function errorText(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

export function refuse({ title, description }: Refusal): void {
  toast.info(title, { id: "updates-refused", description });
}

export const LET_GO_ASKS_ABOVE = 20;

export type LetGoSelection = Pick<
  UpdatesLetGo,
  "selection_token" | "source_count" | "message_count"
>;
type Selected = LetGoSelection | (() => Promise<LetGoSelection | null>);

const NOTHING_TO_LET_GO = "Nothing to let go of.";
const inFlightLetGo = new Set<string>();

export async function letGo(
  { selection, ...input }: Omit<LetGoInput, "dryRun" | "selectionToken"> & { selection: Selected },
  lineIds: readonly string[],
  titleFor?: (count: number) => string,
): Promise<UpdatesLetGo | null> {
  if (refuseWhileDaemonDown("let go")) return null;
  const flightKey = `${input.account ?? "all"}:${input.lineId ?? "all"}:${input.cut}`;
  if (inFlightLetGo.has(flightKey)) return null;
  inFlightLetGo.add(flightKey);
  startLeaving(lineIds);
  let settled = false;
  let claimed: ReturnType<typeof claimUndo> | null = null;
  try {
    const selected = typeof selection === "function" ? await selection() : selection;
    if (selected === null) return null;
    if (selected.message_count === 0) {
      settled = true;
      toast.info(NOTHING_TO_LET_GO);
      return null;
    }
    if (lineIds.length === 1 && lineIds[0])
      useUpdatesHidden.getState().count(lineIds[0], selected.message_count);
    claimed = claimUndo();
    announcePending(
      "digest-let-go",
      titleFor?.(selected.message_count) ?? letGoAllTitle(selected),
      claimed,
    );
    const result = await letGoRequest({
      ...input,
      selectionToken: selected.selection_token,
      dryRun: false,
    });
    const mutationId = result.mutation_id ?? null;
    const reverse = mutationId
      ? async (expiresAt: number, toastId?: string) => {
          const undone = await performUndo(mutationId, expiresAt, toastId);
          await refreshUpdates();
          return undone;
        }
      : null;
    if (result.message_count === 0) {
      claimed.settle(null);
      settled = true;
      toast.info(NOTHING_TO_LET_GO);
      return result;
    }
    const sound = soundFor("digest-let-go");
    if (sound) playSound(sound);
    claimed.settle(
      offerUndo(
        "digest-let-go",
        titleFor?.(result.message_count) ?? letGoAllTitle(result),
        `updates-let-go-${mutationId ?? lineIds.join(",")}`,
        reverse,
        claimed.run,
        mutationId ?? undefined,
      ),
    );
    settled = true;
    const failed = result.items.filter((item) => item.error);
    if (failed.length > 0) {
      toast.error(`Couldn't let go of ${failed.length} of them`, {
        description: failed[0]?.error ?? undefined,
      });
    }
    if (result.undo_unavailable) toast.warning("Let go, but its undo couldn't be saved");
    return result;
  } catch (error) {
    claimed?.settle(null);
    settled = true;
    toast.error("Couldn't let go", { description: errorText(error) });
    useUpdatesHidden.getState().show(lineIds);
    return null;
  } finally {
    if (settled) await refreshUpdates();
    inFlightLetGo.delete(flightKey);
    useUpdatesHidden.getState().show(lineIds);
  }
}

const onlyLine = (line: UpdateLine, digest: UpdatesDigest) => ({
  account: line.account_id,
  cut: digest.cut.at,
  sourceKey: line.source_key,
  lineId: line.id,
});

export function letGoSource(line: UpdateLine, digest: UpdatesDigest, selection: Selected) {
  return letGo({ ...onlyLine(line, digest), selection }, [line.id], (count) =>
    letGoTitle(line, count),
  );
}

export function letGoSmallSource(line: UpdateLine, digest: UpdatesDigest, ask: () => void) {
  return letGoSource(line, digest, async () => {
    const preview = await letGoRequest({ ...onlyLine(line, digest), dryRun: true });
    if (preview.message_count <= LET_GO_ASKS_ABOVE) {
      return preview;
    }
    ask();
    return null;
  });
}

const inFlightTodos = new Set<string>();

export async function needsMe(line: UpdateLine): Promise<void> {
  const messageId = line.fact_message_id ?? line.latest_message_id;
  if (!messageId) {
    toast.info("This one has no email to make a to-do from");
    return;
  }
  if (line.in_todo || line.todo_id || inFlightTodos.has(messageId)) {
    toast.info("Already in Todos", { id: `updates-todo-${messageId}` });
    return;
  }
  inFlightTodos.add(messageId);
  try {
    await makeTodo({ messageId, title: line.todo_title });
    await refreshUpdates();
  } finally {
    inFlightTodos.delete(messageId);
  }
}

export async function tuneSource(line: UpdateLine, setting: UpdateSetting): Promise<void> {
  if (refuseWhileDaemonDown("tune it")) return;
  const claim = claimUndo();
  try {
    const change = await setSourceRequest({
      accountId: line.account_id,
      source: line.source_key,
      setting,
    });
    const prior = change.prior;
    const reverse =
      prior === setting
        ? null
        : async (expiresAt: number, toastId?: string) => {
            try {
              await setSourceRequest({
                accountId: line.account_id,
                source: line.source_key,
                setting: prior,
                expiresAt,
              });
              sayUndone(toastId);
              return true;
            } catch (error) {
              toast.error("Undo failed", { description: errorText(error) });
              return false;
            } finally {
              await refreshUpdates();
            }
          };
    claim.settle(
      offerUndo(
        "move-sender",
        tuneToast(displaySourceName(line.source_name), setting),
        `updates-tune-${line.source_key}`,
        reverse,
        claim.run,
      ),
    );
  } catch (error) {
    claim.settle(null);
    toast.error("Couldn't tune it", { description: errorText(error) });
  } finally {
    await refreshUpdates();
  }
}

export function sweepSource(line: UpdateLine): void {
  if (!line.sender_email) return;
  openMailDialog({
    kind: "sweep",
    scope: { accountId: line.account_id, senderEmail: line.sender_email },
    senderLabel: displaySourceName(line.source_name),
  });
}

export async function setSourcePin(line: UpdateLine, pinned: boolean): Promise<void> {
  const messageId = line.latest_message_id;
  if (!messageId) return;
  if (refuseWhileDaemonDown(pinned ? "pin it" : "unpin it")) return;
  const claim = claimUndo({ about: null });
  try {
    const result = await pinMessages([messageId], pinned);
    await refreshUpdates();
    const changed = result.changed > 0;
    const reverse = !changed
      ? null
      : async (expiresAt: number, toastId?: string) => {
          try {
            await pinMessages([messageId], !pinned, expiresAt);
            await refreshUpdates();
            sayUndone(toastId);
            return true;
          } catch (error) {
            toast.error("Undo failed", { description: errorText(error) });
            return false;
          }
        };
    claim.settle(
      offerUndo(
        "pin",
        !changed && pinned
          ? "Already pinned: a sweep leaves it here"
          : !changed
            ? "Already unpinned"
            : pinned
              ? "Pinned: a sweep leaves it here"
              : "Unpinned",
        `updates-pin-${line.id}`,
        reverse,
        claim.run,
      ),
    );
  } catch (error) {
    claim.settle(null);
    toast.error(pinned ? "Couldn't pin" : "Couldn't unpin", { description: errorText(error) });
  }
}

export function togglePinSource(line: UpdateLine): Promise<void> {
  return setSourcePin(line, !line.latest_message_pinned);
}
