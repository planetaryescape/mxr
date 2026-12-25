import { afterEach, expect, test, vi } from "vitest";

import { useUndo } from "@/state/undoStore";
import * as modeDone from "@/features/modes/modeDone";

import { todoFixture } from "./testing";

const setCatchup = vi.fn<(...args: unknown[]) => Promise<unknown>>();
const setTodoState = vi.fn<(...args: unknown[]) => Promise<unknown>>();

const scheduleTodo = vi.fn<(...args: unknown[]) => Promise<unknown>>();
const fetchSnoozePresets = vi.fn<() => Promise<unknown>>();

vi.mock("@/features/mailbox/api", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/features/mailbox/api")>()),
  fetchSnoozePresets: () => fetchSnoozePresets(),
}));
vi.mock("./api", async (importOriginal) => ({
  ...(await importOriginal<typeof import("./api")>()),
  setCatchup: (...args: unknown[]) => setCatchup(...args),
  scheduleTodo: (...args: unknown[]) => scheduleTodo(...args),
  setTodoState: (...args: unknown[]) => setTodoState(...args),
}));

const { putOff, tickOff, useTodoHidden } = await import("./todoVerbs");

afterEach(() => {
  scheduleTodo.mockReset();
  fetchSnoozePresets.mockReset();
  setCatchup.mockReset();
  setTodoState.mockReset();
  useUndo.getState().clear();
  vi.restoreAllMocks();
  useTodoHidden.setState({ hidden: new Set(), leaving: new Set() });
});

test("duplicate tick-off cannot reveal the task before its original request settles", async () => {
  let finish!: (done: boolean) => void;
  const request = vi
    .spyOn(modeDone, "markModeDone")
    .mockImplementationOnce(() => new Promise<boolean>((resolve) => (finish = resolve)))
    .mockResolvedValue(false);
  const todo = todoFixture();
  const first = tickOff(todo);
  useTodoHidden.getState().hide([todo.id]);
  await tickOff(todo);
  const hiddenWhilePending = useTodoHidden.getState().hidden.has(todo.id);
  finish(true);
  await first;
  expect(request).toHaveBeenCalledTimes(1);
  expect(hiddenWhilePending).toBe(true);
  expect(useTodoHidden.getState().hidden.has(todo.id)).toBe(false);
});

test("one key puts a to-do off to the daemon's own time, and Undo gives the old one back", async () => {
  const todo = todoFixture({ scheduled_for: "2026-12-20T08:00:00Z" });
  scheduleTodo.mockResolvedValue({ changed: [todo], summary: "" });
  fetchSnoozePresets.mockResolvedValue({
    presets: [
      { id: "in_3_days", description: "Mon 28 Dec, 08:00", wakeAt: "2026-12-28T08:00:00Z" },
    ],
  });

  await putOff(todo, "in_3_days");
  expect(scheduleTodo).toHaveBeenCalledExactlyOnceWith(todo.id, "2026-12-28T08:00:00Z");

  await useUndo.getState().lastUndo?.();
  expect(scheduleTodo).toHaveBeenLastCalledWith(
    todo.id,
    "2026-12-20T08:00:00Z",
    expect.any(Number),
  );
});

test("This evening means tomorrow evening once the evening hour has passed", async () => {
  const todo = todoFixture();
  scheduleTodo.mockResolvedValue({ changed: [todo], summary: "" });
  fetchSnoozePresets.mockResolvedValue({ presets: [] });

  await putOff(todo, "tonight");
  expect(scheduleTodo).toHaveBeenCalledExactlyOnceWith(todo.id, "tomorrow evening");

  await putOff(todo, "monday");
  expect(scheduleTodo).toHaveBeenCalledTimes(1);
});
