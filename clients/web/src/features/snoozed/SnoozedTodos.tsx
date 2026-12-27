import { useQuery } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";

import { fetchRunway, TODO_KEY, type Todo, type TodoRunway } from "@/features/todo/api";
import { runwayItems } from "@/features/todo/todoRows";
import { dueFace } from "@/features/todo/todoFacts";
import { useUiPrefs } from "@/state/uiPrefsStore";

const until = (todo: Todo) => (todo.scheduled_for ? Date.parse(todo.scheduled_for) : 0);

export function snoozedTodos(runway: TodoRunway, now: Date): Todo[] {
  return runwayItems(runway, { whenever: true, done: false })
    .map(({ todo }) => todo)
    .filter((todo) => until(todo) > now.getTime())
    .toSorted((a, b) => until(a) - until(b));
}

export function useSnoozedTodos(): Todo[] {
  const account = useUiPrefs((s) => s.accountScope);
  const runway = useQuery({
    queryKey: [...TODO_KEY, "snoozed", account ?? "all"],
    queryFn: () => fetchRunway(account, false),
  });
  return runway.data ? snoozedTodos(runway.data, new Date()) : [];
}

export function SnoozedTodos({ todos }: { todos: readonly Todo[] }) {
  const now = new Date();
  return (
    <section aria-labelledby="snoozed-todos">
      <h2 id="snoozed-todos" className="type-eyebrow text-text-2">
        To-dos <span className="font-normal tabular-nums">{todos.length}</span>
      </h2>
      <ul className="-mx-2 mt-1">
        {todos.map((todo) => (
          <li key={todo.id}>
            <Link
              to="/todos"
              search={{ row: todo.id }}
              className="type-body flex min-h-9 items-center gap-3 rounded-lg px-2 pointer-coarse:min-h-11 hover:bg-subtle"
            >
              <span className="min-w-0 flex-1 truncate text-text-1">{todo.title}</span>
              <span className="type-meta shrink-0 text-text-2">{dueFace(todo, now).text}</span>
            </Link>
          </li>
        ))}
      </ul>
    </section>
  );
}
