import { beforeEach, expect, test, vi } from "vitest";

import { otherPersonEmail, otherPersonFirstName } from "./otherPerson";
import type { MailTarget } from "./target";

const http = vi.hoisted(() => ({ send: vi.fn<(path: string) => Promise<unknown>>() }));
vi.mock("@/api/client", async (original) => ({
  ...(await original<typeof import("@/api/client")>()),
  ...(await import("@/test/bridge")).mockBridge(http.send),
}));

const target = {
  threadId: "thread-1",
  primary: { sender: "Alex", sender_detail: "alex@example.com" },
} as MailTarget;

beforeEach(() => {
  http.send.mockReset();
});

test("a conversation you answered last still points at the other person", async () => {
  http.send.mockResolvedValue({ context: { counterparty: { email: "maya@example.com" } } });
  expect(await otherPersonEmail(target)).toBe("maya@example.com");
});

test("falls back to the last sender when nobody else is in it or the lookup fails", async () => {
  http.send.mockResolvedValueOnce({ context: {} });
  expect(await otherPersonEmail(target)).toBe("alex@example.com");
  http.send.mockRejectedValueOnce(new Error("offline"));
  expect(await otherPersonEmail(target)).toBe("alex@example.com");
});

test("a reply to-do names the other person, never you", async () => {
  http.send.mockResolvedValueOnce({
    context: { counterparty: { display_name: "Maya Lin", email: "maya@example.com" } },
  });
  expect(await otherPersonFirstName(target)).toBe("Maya");
  http.send.mockResolvedValueOnce({ context: {} });
  expect(await otherPersonFirstName(target)).toBe("");
  http.send.mockRejectedValueOnce(new Error("offline"));
  expect(await otherPersonFirstName(target)).toBe("alex");
});
