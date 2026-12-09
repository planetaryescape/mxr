import { afterEach, describe, expect, test, vi } from "vitest";

import {
  gmailAccountConfig,
  outlookAccountConfig,
  outlookWorkAccountConfig,
  startAuthSession,
} from "./api";

const api = vi.hoisted(() => ({
  fetch: vi.fn<(path: string, opts?: unknown) => Promise<unknown>>(),
}));

vi.mock("@/api/client", () => ({
  apiFetch: api.fetch,
}));

function startBody(): Record<string, unknown> {
  const call = api.fetch.mock.calls.at(-1);
  const opts = call?.[1] as { body?: Record<string, unknown> } | undefined;
  return opts?.body ?? {};
}

describe("startAuthSession flow selection", () => {
  afterEach(() => vi.clearAllMocks());

  test("Gmail accounts use the loopback flow (auto), not device-code", async () => {
    api.fetch.mockResolvedValue({ session: { session_id: "s1", state: "starting" } });

    await startAuthSession(gmailAccountConfig("user@gmail.com"));

    expect(startBody().flow).toBe("auto");
  });

  test("Outlook personal and Microsoft 365 work accounts keep the device-code flow", async () => {
    api.fetch.mockResolvedValue({ session: { session_id: "s2", state: "starting" } });

    await startAuthSession(outlookAccountConfig("user@outlook.com"));
    expect(startBody().flow).toBe("device");

    await startAuthSession(outlookWorkAccountConfig("user@firm.co.uk"));
    expect(startBody().flow).toBe("device");
    expect((startBody().account as { sync?: { type?: string } }).sync?.type).toBe("outlook_work");
  });
});
