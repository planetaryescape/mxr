/* @vitest-environment jsdom */
import { QueryClient } from "@tanstack/react-query";
import { afterEach, beforeEach, expect, test, vi } from "vitest";

import { setActiveQueryClient } from "@/lib/queryClient";

import { refreshAnswered, rememberTopicPage } from "./api";

const NOOR = "person:noor@example.com";
const key = (topic: string | null) => ["messages-mode", "person", "all", NOOR, topic];
let client: QueryClient;

beforeEach(() => {
  client = new QueryClient();
  setActiveQueryClient(client);
});
afterEach(() => client.clear());

test("a page that is already loaded opens its topic at once, with its own age", () => {
  client.setQueryData(key(null), "page", { updatedAt: 1_000 });
  rememberTopicPage(NOOR, "topic-1");
  expect(client.getQueryState(key("topic-1"))).toMatchObject({
    data: "page",
    dataUpdatedAt: 1_000,
  });
});

test("an older page never replaces a newer one with your reply in it", () => {
  client.setQueryData(key(null), "before the reply", { updatedAt: 1_000 });
  client.setQueryData(key("topic-1"), "with the reply", { updatedAt: 2_000 });
  rememberTopicPage(NOOR, "topic-1");
  expect(client.getQueryData(key("topic-1"))).toBe("with the reply");
});

test("a page that mail has overtaken does not hide that the topic must load again", async () => {
  client.setQueryData(key(null), "before the reply", { updatedAt: 2_000 });
  client.setQueryData(key("topic-1"), "before the reply", { updatedAt: 1_000 });
  await client.invalidateQueries({ queryKey: ["messages-mode"] });
  rememberTopicPage(NOOR, "topic-1");
  expect(client.getQueryState(key("topic-1"))?.isInvalidated).toBe(true);
});

test("a send loads its conversation again while you read another one", async () => {
  const load = vi.fn<() => Promise<object>>(async () => ({
    conversation: { thread_id: "topic-1" },
  }));
  const other = vi.fn<() => Promise<object>>(async () => ({
    conversation: { thread_id: "topic-2" },
  }));
  await client.prefetchQuery({ queryKey: key("topic-1"), queryFn: load });
  await client.prefetchQuery({ queryKey: key("topic-2"), queryFn: other });
  await refreshAnswered("topic-1");
  expect(load).toHaveBeenCalledTimes(2);
  expect(other).toHaveBeenCalledTimes(1);
});
