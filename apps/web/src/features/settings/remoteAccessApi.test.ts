import { afterEach, describe, expect, test, vi } from "vitest";

import { PROTOCOL_VERSION } from "mxr-client";

import { fetchRemoteAccessOverview } from "./remoteAccessApi";

afterEach(() => {
  vi.unstubAllGlobals();
});

describe("remote access requests", () => {
  test("declare the page's protocol so the host keeps grants this page can read", async () => {
    const fetch = vi
      .fn<typeof globalThis.fetch>()
      .mockImplementation(async () => Response.json({ clients: [], token: "test-token" }));
    vi.stubGlobal("fetch", fetch);

    await fetchRemoteAccessOverview();

    const call = fetch.mock.calls.find(([url]) => String(url).endsWith("/remote/access/overview"));
    const init = call?.[1] ?? {};
    expect(init.method).toBe("GET");
    expect(init.credentials ?? "same-origin").toBe("same-origin");
    expect(new Headers(init.headers).get("X-Mxr-Protocol")).toBe(String(PROTOCOL_VERSION));
  });
});
