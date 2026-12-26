import { toast } from "sonner";
import { beforeEach, expect, test, vi } from "vitest";

import { newMessageIntent, useComposeUi } from "@/features/compose/composeUiStore";
import { ActionRegistry } from "@/lib/actions/registry";
import type { ActionContext } from "@/lib/actions/types";

import { runMenuAction } from "./useDesktopMenu";

vi.mock("sonner", () => ({ toast: vi.fn<() => void>() }));

beforeEach(() => vi.clearAllMocks());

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
  expect(toast).toHaveBeenCalledExactlyOnceWith("mail.done has to wait", {
    description: "Press Esc to close the open window, then try again.",
  });
  runMenuAction(["mail.done"], registry, context, () => false);
  expect(run).toHaveBeenCalledOnce();
});

test("a menu item says why it waits while you write", () => {
  useComposeUi.setState({ intent: newMessageIntent() });
  try {
    runMenuAction(
      ["nav.settings"],
      registryOf({ "nav.settings": { run: vi.fn<() => void>(), here: true } }),
      context,
      () => true,
    );
    expect(toast).toHaveBeenCalledExactlyOnceWith("nav.settings has to wait", {
      description: "Press Esc to save and close your message, then try again.",
    });
  } finally {
    useComposeUi.setState({ intent: null });
  }
});
