import { createMemoryHistory, createRouter } from "@tanstack/react-router";
import { expect, test } from "vitest";

import { routeTree } from "@/routeTree.gen";

async function land(path: string) {
  const router = createRouter({
    routeTree,
    history: createMemoryHistory({ initialEntries: [path] }),
    context: {} as never,
  });
  await router.load();
  return router.state.location.href;
}

test.each([
  ["/todo", "/todos"],
  ["/todo?row=todo_1", "/todos?row=todo_1"],
  ["/todo/thread-1?mid=m1&title=Pay%20now", "/todos/thread-1?mid=m1&title=Pay+now"],
  ["/updates?row=line-1", "/notices?row=line-1"],
  ["/updates/thread-1", "/notices/thread-1"],
  ["/reading?view=later", "/newsletters?view=later"],
  ["/reading/thread-1", "/newsletters/thread-1"],
  ["/reading/item/m1%3A2?as=article", "/newsletters/item/m1%3A2?as=article"],
  ["/archive?q=lisbon", "/records?q=lisbon"],
  ["/archive/thread-1", "/records/thread-1"],
  ["/paper-trail", "/notices"],
  ["/paper-trail/thread-1?row=line-1", "/notices/thread-1?row=line-1"],
])("%s opens %s", async (old, current) => {
  const landed = await land(old);
  expect(landed).toBe(await land(current));
  expect(landed.startsWith(current.split("?")[0] ?? "")).toBe(true);
});
