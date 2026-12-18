import { afterEach, describe, expect, test, vi } from "vitest";

import { EXPECTED_IPC_PROTOCOL_VERSION } from "@/lib/protocolCompatibility";

import { fetchRemoteAccessOverview, PEER_PROTOCOL_HEADER } from "./remoteAccessApi";

afterEach(() => {
  vi.unstubAllGlobals();
});

describe("remote access requests", () => {
  test("declare the page's protocol so the host keeps grants this page can read", async () => {
    const fetch = vi
      .fn<typeof globalThis.fetch>()
      .mockResolvedValue(new Response(JSON.stringify({ clients: [] }), { status: 200 }));
    vi.stubGlobal("fetch", fetch);

    await fetchRemoteAccessOverview();

    const init = fetch.mock.calls[0]?.[1] ?? {};
    expect(init.method).toBe("GET");
    expect(init.credentials).toBe("same-origin");
    expect(new Headers(init.headers).get(PEER_PROTOCOL_HEADER)).toBe(
      String(EXPECTED_IPC_PROTOCOL_VERSION),
    );
  });
});
