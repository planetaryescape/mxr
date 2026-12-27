import { useMemo, useRef } from "react";

import { useComposeUi } from "@/features/compose/composeUiStore";
import {
  projectRows,
  removesFromLens,
  rowMessageIds,
  usePendingMailOps,
} from "@/features/mail-actions/pendingMailOps";
import { rowKey } from "@/features/mailbox/rowKey";
import type { MessageGroupView, MessageRowView, ThreadResponse } from "@/features/mailbox/types";
import { holdPlace } from "@/lib/holdPlace";
import { getActiveQueryClient } from "@/lib/queryClient";
import { changedHere, useOwnChanges } from "@/state/ownChangeStore";
import { useSelection } from "@/state/selectionStore";

export interface Listed {
  id: string;
  threadIds: readonly string[];
  messageIds?: readonly string[];
}

export interface StayOpen {
  openId: string | null;
  scope: string;
  keepOpened?: boolean;
}

export function letterIsOpen(): boolean {
  const { intent, surface } = useComposeUi.getState();
  return intent !== null && surface === "inline";
}

function messagesOf(threadId: string): readonly string[] {
  const thread = getActiveQueryClient()?.getQueryData<ThreadResponse>(["thread", threadId]);
  if (!thread) return [];
  return [...(thread.thread.message_ids ?? []), ...thread.messages.map((message) => message.id)];
}

function useStays<T>({ openId, scope, keepOpened = false }: StayOpen) {
  const changes = useOwnChanges((s) => s.changes);
  const memory = useRef<{ scope: string; openedAt: Map<string, number>; last: readonly T[] }>({
    scope,
    openedAt: new Map(),
    last: [],
  });
  const stays = useMemo(() => {
    if (memory.current.scope !== scope) {
      memory.current = { scope, openedAt: new Map(), last: [] };
    }
    const { openedAt } = memory.current;
    if (!keepOpened) for (const id of openedAt.keys()) if (id !== openId) openedAt.delete(id);
    if (openId && !openedAt.has(openId)) openedAt.set(openId, Date.now());
    return ({ id, threadIds, messageIds = [] }: Listed, selected = false): boolean => {
      const since = openedAt.get(id) ?? (selected ? 0 : undefined);
      if (since === undefined) return false;
      return !changedHere(
        changes,
        {
          threadIds,
          messageIds: [...messageIds, ...threadIds.flatMap(messagesOf)],
          openedAt: since,
        },
        { named: id !== openId || letterIsOpen() },
      );
    };
  }, [changes, keepOpened, openId, scope]);
  return { memory, stays };
}

export function useStayListed<T extends Listed>(
  items: readonly T[],
  options: StayOpen,
): { items: readonly T[]; isHeld: (id: string) => boolean } {
  const { memory, stays } = useStays<T>(options);
  return useMemo(() => {
    const held = holdPlace(items, memory.current.last, (item) => item.id, stays);
    memory.current.last = held;
    const listed = new Set(items.map((item) => item.id));
    const kept = new Set(held.flatMap((item) => (listed.has(item.id) ? [] : [item.id])));
    return { items: held, isHeld: (id: string) => kept.has(id) };
  }, [items, memory, stays]);
}

const rowId = (row: MessageRowView) => `${row.id}:${row.attachment_id ?? ""}`;

const STAYING = { kind: "other" } as const;

export function useStayInGroups(
  groups: readonly MessageGroupView[],
  options: StayOpen,
): readonly MessageGroupView[] {
  const { memory, stays } = useStays<MessageGroupView>(options);
  const ops = usePendingMailOps((s) => s.ops);
  const selection = useSelection((s) => s.ids);
  return useMemo(() => {
    const listed = new Set(groups.flatMap((group) => group.rows.map((row) => row.thread_id)));
    const { last, openedAt } = memory.current;
    const remembered = (row: MessageRowView) =>
      !listed.has(row.thread_id) && (openedAt.has(row.thread_id) || selection.has(rowKey(row)));
    const staying = (row: MessageRowView) =>
      remembered(row) &&
      stays(
        { id: row.thread_id, threadIds: [row.thread_id], messageIds: rowMessageIds(row) },
        selection.has(rowKey(row)),
      );
    if (!last.some((group) => group.rows.some(remembered))) {
      memory.current.last = groups;
      return groups;
    }
    const now = new Map(groups.map((group) => [group.id, group.rows]));
    const flags = ops.filter((op) => !removesFromLens(op, STAYING));
    const before = new Map(
      last.map((group) => [group.id, projectRows(group.rows, flags, STAYING)]),
    );
    const held = holdPlace(
      groups,
      last,
      (group) => group.id,
      (group) => group.rows.some(remembered),
    ).map((group) =>
      Object.assign({}, group, {
        rows: [
          ...holdPlace(now.get(group.id) ?? [], before.get(group.id) ?? [], rowId, remembered),
        ],
      }),
    );
    memory.current.last = held;
    if (!held.some((group) => group.rows.some(staying))) return groups;
    return held.flatMap((group) => {
      const rows = group.rows.filter((row) => listed.has(row.thread_id) || staying(row));
      return rows.length > 0 ? [Object.assign({}, group, { rows })] : [];
    });
  }, [groups, memory, ops, selection, stays]);
}
