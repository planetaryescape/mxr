import type { Query, QueryClient } from "@tanstack/react-query";

import { markPagesChanged } from "@/features/mailbox/mailboxPages";
import { listsLoaded } from "@/lib/listsLoaded";
import { getActiveQueryClient } from "@/lib/queryClient";

const MAIL_QUERY_ROOTS = new Set([
  "mailbox",
  "thread",
  "shell",
  "search",
  "search-groups",
  "search-palette",
  "reply-queue",
  "owed",
  "desk",
  "message-kind",
  "snoozed",
  "saved-search-counts",
  "now",
  "messages-mode",
  "todos",
  "mode-membership",
  "mode-guide",
  "reading",
  "arrivals",
  "arrival-modes",
  "corrections",
  "updates",
  "records",
  "screener",
  "screener-decisions",
  "deliveries",
  "invites",
  "rail",
]);

const NOT_LISTS = new Set(["thread", "message-kind", "search-palette", "mode-guide"]);

export function isMailList(query: Pick<Query, "queryKey">): boolean {
  const root = String(query.queryKey[0]);
  if (root === "reading") return query.queryKey[1] === "edition";
  return MAIL_QUERY_ROOTS.has(root) && !NOT_LISTS.has(root);
}

const isMailQuery = (query: Pick<Query, "queryKey">) =>
  MAIL_QUERY_ROOTS.has(String(query.queryKey[0]));

const EVENT_SPREAD_MS = 250;
const EVENT_WAIT_MS = 700;
const HOLD_FOR_CHANGE_MS = 2_000;
const LONGEST_HOLD_MS = 30_000;

interface PlannedReload {
  timer: ReturnType<typeof setTimeout>;
  at: number;
  done: Promise<void>;
  finish: () => void;
  ownChange: boolean;
}

interface MailReloads {
  planned: PlannedReload | null;
  changing: number;
  holding: number;
  heard: boolean;
  waiting: boolean;
}

const reloads = new WeakMap<QueryClient, MailReloads>();

function reloadsOf(qc: QueryClient): MailReloads {
  const held = reloads.get(qc);
  if (held) return held;
  const fresh = { planned: null, changing: 0, holding: 0, heard: false, waiting: false };
  reloads.set(qc, fresh);
  return fresh;
}

function pageHidden(): boolean {
  return typeof document !== "undefined" && document.visibilityState === "hidden";
}

export async function invalidateMailQueries(qc: QueryClient | null = getActiveQueryClient()) {
  if (!qc) return;
  await qc.invalidateQueries({ predicate: isMailQuery });
}

export async function reloadStaleMailQueries(qc: QueryClient): Promise<void> {
  await qc.refetchQueries({
    type: "active",
    predicate: (query) => isMailQuery(query) && query.state.isInvalidated,
  });
}

function letWaitersGo(plan: PlannedReload | null): void {
  if (!plan) return;
  plan.finish();
  const { promise, resolve } = withResolvers();
  plan.done = promise;
  plan.finish = resolve;
}

function planReload(qc: QueryClient, delay: number, ownChange: boolean): Promise<void> {
  const state = reloadsOf(qc);
  const at = Date.now() + delay;
  const run = async () => {
    const plan = state.planned;
    if (!plan) return;
    if (state.holding > 0) {
      letWaitersGo(plan);
      plan.at = Date.now() + HOLD_FOR_CHANGE_MS;
      plan.timer = setTimeout(() => void run(), HOLD_FOR_CHANGE_MS);
      return;
    }
    state.planned = null;
    state.waiting = false;
    await qc
      .invalidateQueries({
        predicate: isMailQuery,
        refetchType: plan.ownChange || !pageHidden() ? "active" : "none",
      })
      .catch(() => undefined);
    await listsLoaded({ predicate: isMailList });
    plan.finish();
  };
  const planned = state.planned;
  if (planned) {
    planned.ownChange ||= ownChange;
    if (at < planned.at) {
      clearTimeout(planned.timer);
      planned.at = at;
      planned.timer = setTimeout(() => void run(), delay);
    }
    return planned.done;
  }
  const { promise: done, resolve: finish } = withResolvers();
  state.planned = { at, done, finish, ownChange, timer: setTimeout(() => void run(), delay) };
  return done;
}

function withResolvers(): { promise: Promise<void>; resolve: () => void } {
  let resolve!: () => void;
  const promise = new Promise<void>((settle) => {
    resolve = settle;
  });
  return { promise, resolve };
}

export function onMailChangedEvent(qc: QueryClient): void {
  const state = reloadsOf(qc);
  if (state.changing > 0) {
    state.heard = true;
    void planReload(qc, HOLD_FOR_CHANGE_MS, false);
    return;
  }
  void planReload(qc, state.waiting ? 0 : EVENT_SPREAD_MS, false);
}

export interface MailChange {
  settled: (messageIds?: readonly string[]) => Promise<void>;
  abandoned: () => void;
}

export function beginMailChange(
  qc: QueryClient | null = getActiveQueryClient(),
  { holdLists = false }: { holdLists?: boolean } = {},
): MailChange {
  if (!qc) return { settled: () => Promise.resolve(), abandoned: () => undefined };
  const state = reloadsOf(qc);
  state.changing += 1;
  let holding = holdLists;
  const letGo = () => {
    if (!holding) return;
    holding = false;
    state.holding -= 1;
  };
  if (holdLists) {
    state.holding += 1;
    letWaitersGo(state.planned);
  }
  const longest = holdLists ? setTimeout(letGo, LONGEST_HOLD_MS) : undefined;
  let open = true;
  const end = () => {
    if (!open) return;
    open = false;
    state.changing -= 1;
    clearTimeout(longest);
    letGo();
    if (state.changing === 0) state.heard = false;
  };
  return {
    settled: async (messageIds = []) => {
      const { heard } = state;
      end();
      markPagesChanged(qc, messageIds);
      state.waiting = true;
      const reloaded = planReload(qc, heard ? 0 : EVENT_WAIT_MS, true);
      if (state.holding === 0) await reloaded;
    },
    abandoned: end,
  };
}
