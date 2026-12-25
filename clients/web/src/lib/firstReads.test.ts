import { afterEach, beforeEach, expect, test, vi } from "vitest";

import { fetchMailbox, fetchThread, mailboxPageParams } from "@/features/mailbox/api";
import { fetchMessages } from "@/features/messages/api";
import { NO_FILTER } from "@/features/messages/filters";
import { fetchNow } from "@/features/now/api";
import { fetchThreadContext } from "@/features/thread/context/api";
import { fetchRunway } from "@/features/todo/api";
import { routeCodeScript } from "./routeCodePlugin";

const asked: string[] = [];
let status = 200;

function openPage(path: string) {
  window.history.replaceState(null, "", path);
  new Function(routeCodeScript([], "/"))();
}

beforeEach(() => {
  status = 200;
  asked.length = 0;
  localStorage.setItem("mxr.bridgeToken", "test-token");
  vi.stubGlobal("fetch", async (input: string) => {
    const url = new URL(input);
    asked.push(url.pathname + url.search);
    return Response.json({ at: asked.length }, { status });
  });
});

afterEach(() => {
  delete window.mxrFirstReads;
  localStorage.clear();
  window.history.replaceState(null, "", "/");
});

const inbox = (account: string | null) =>
  fetchMailbox({
    ...mailboxPageParams({ lens_kind: "inbox" }, "threads", account),
    offset: 0,
  });

test.each([
  ["/", [() => fetchNow("work")]],
  ["/now", [() => fetchNow("work")]],
  ["/messages", [() => fetchMessages("work", NO_FILTER)]],
  ["/todos", [() => fetchRunway("work", true)]],
  ["/m/inbox", [() => inbox("work")]],
  [
    "/m/inbox/t1",
    [() => inbox("work"), () => fetchThread("t1", {}), () => fetchThreadContext("t1")],
  ],
])("%s takes its first answers from the early requests", async (path, reads) => {
  localStorage.setItem("mxr.uiPrefs", JSON.stringify({ state: { accountScope: "work" } }));
  openPage(path);
  expect(asked).toHaveLength(reads.length);
  await Promise.all(reads.map((read) => read()));
  expect(asked).toHaveLength(reads.length);
  await reads[0]!();
  expect(asked).toHaveLength(reads.length + 1);
});

test("an early answer that failed is asked for again", async () => {
  status = 500;
  openPage("/now");
  status = 200;
  await vi.waitFor(() => expect(asked).toHaveLength(1));
  await expect(fetchNow(null)).resolves.toBeUndefined();
  expect(asked).toEqual(["/api/v1/mail/now", "/api/v1/mail/now"]);
});

test.each([
  ["another page", () => openPage("/settings")],
  ["no token", () => (localStorage.removeItem("mxr.bridgeToken"), openPage("/now"))],
  [
    "another mxr",
    () => (localStorage.setItem("mxr.bridgeUrl", "https://x.test"), openPage("/now")),
  ],
  ["a filter in the address", () => openPage("/messages?turn=all")],
])("%s asks for nothing early", (_, open) => {
  open();
  expect(asked).toEqual([]);
});

test("an answer read with another token is not used", async () => {
  openPage("/now");
  localStorage.setItem("mxr.bridgeToken", "new-token");
  await fetchNow(null);
  expect(asked).toHaveLength(2);
});
