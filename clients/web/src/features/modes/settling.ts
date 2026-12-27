import { useTodoHidden } from "@/features/todo/todoVerbs";
import { useUpdatesHidden } from "@/features/updates/updatesVerbs";
import { useDelayedPending } from "@/hooks/useDelayedPending";

import { useModeDone, type HiddenByMode } from "./modeDone";

const DIMMED = "text-text-3";
const DIM_AFTER_MS = 300;

interface PendingLines {
  todos: boolean;
  notices: boolean;
}

export function isSettling(place: string, done: HiddenByMode, pending: PendingLines): boolean {
  switch (place) {
    case "now":
      return pending.todos || Object.values(done).some((threads) => threads.size > 0);
    case "todo":
      return pending.todos || done.todo.size > 0;
    case "updates":
      return pending.notices || done.updates.size > 0;
    case "messages":
      return done.messages.size > 0;
    default:
      return false;
  }
}

export function useSettling(place: string): { "aria-busy"?: true; className?: string } {
  const todos = useTodoHidden((s) => s.hidden.size > 0 || s.leaving.size > 0);
  const notices = useUpdatesHidden((s) => s.hidden.size > 0 || s.leaving.size > 0);
  const settling = useModeDone((s) => isSettling(place, s.hidden, { todos, notices }));
  const dimmed = useDelayedPending(settling, DIM_AFTER_MS) === "skeleton";
  return {
    ...(settling ? { "aria-busy": true } : {}),
    ...(dimmed ? { className: DIMMED } : {}),
  };
}
