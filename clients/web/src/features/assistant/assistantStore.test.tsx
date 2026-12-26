/* @vitest-environment jsdom */

import { beforeEach, expect, test, vi } from "vitest";

beforeEach(() => {
  vi.resetModules();
});

async function reloadWithAssistantOpen({ narrow }: { narrow: boolean }) {
  localStorage.setItem(
    "mxr:assistant",
    JSON.stringify({ state: { open: true, conversationId: "c1" }, version: 0 }),
  );
  vi.stubGlobal("matchMedia", (media: string) => ({ matches: narrow, media }));
  const { useAssistantUi } = await import("./assistantStore");
  return useAssistantUi.getState();
}

test("an assistant left open does not cover the page after a reload in a narrow window", async () => {
  expect(await reloadWithAssistantOpen({ narrow: true })).toMatchObject({
    open: false,
    conversationId: "c1",
  });
});

test("an assistant left open beside the page is still open after a reload", async () => {
  expect(await reloadWithAssistantOpen({ narrow: false })).toMatchObject({
    open: true,
    conversationId: "c1",
  });
});
