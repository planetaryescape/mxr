import { expect, test, vi } from "vitest";

import { ActionRegistry } from "@/lib/actions/registry";
import type { ActionContext } from "@/lib/actions/types";

import { runMenuAction } from "./useDesktopMenu";

const context = (): ActionContext => ({
  path: "/todos",
  activePane: "mailbox",
  scopes: ["global"],
  selectionCount: 0,
  accountCount: 1,
  hasFocusedThread: false,
  isFirstAccountOnly: true,
});

function registryOf(actions: Record<string, { run: () => void; here: boolean }>): ActionRegistry {
  const registry = new ActionRegistry();
  for (const [id, { run, here }] of Object.entries(actions)) {
    registry.define({
      id,
      label: id,
      group: "Mail",
      scopes: ["global"],
      run,
      when: () => here,
    });
  }
  return registry;
}

test("a menu item with several actions runs the first one that works here", () => {
  const mail = vi.fn<() => void>();
  const todo = vi.fn<() => void>();
  const registry = registryOf({
    "mail.done": { run: mail, here: false },
    "todo.done": { run: todo, here: true },
  });
  runMenuAction(["mail.done", "gone", "todo.done"], registry, context, () => false);
  expect(mail).not.toHaveBeenCalled();
  expect(todo).toHaveBeenCalledOnce();
});

test("nothing runs while a dialog has the keys", () => {
  const run = vi.fn<() => void>();
  const registry = registryOf({ "mail.done": { run, here: true } });
  runMenuAction(["mail.done"], registry, context, () => true);
  expect(run).not.toHaveBeenCalled();
  runMenuAction(["mail.done"], registry, context, () => false);
  expect(run).toHaveBeenCalledOnce();
});
