import { useTodoHidden } from "@/features/todo/todoVerbs";

import { useUpdatesHidden } from "@/features/updates/updatesVerbs";

import { useModeDone, type HiddenByMode } from "./modeDone";

const SETTLING_CLASS = "opacity-60 transition-opacity delay-300 duration-base";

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
  return settling ? { "aria-busy": true, className: SETTLING_CLASS } : {};
}
