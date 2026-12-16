import { QueryClient } from "@tanstack/react-query";
import { describe, expect, test } from "vitest";

import type { WorkspaceBinding } from "./workspaceOwner";
import { isCacheableReadQueryKey, OFFLINE_CACHE_TTL_MS, OfflineReadCache } from "./offlineCache";
import { createFakeIdbFactory } from "./offlineCacheTestIdb";

const bindingA: WorkspaceBinding = {
  target: "https://descartes.example",
  workspace: { workspace_id: "ws-a", recovery_generation: "gen-1" },
};

const bindingB: WorkspaceBinding = {
  target: "https://descartes.example",
  workspace: { workspace_id: "ws-a", recovery_generation: "gen-2" },
};

const bindingOtherHost: WorkspaceBinding = {
  target: "https://other.example",
  workspace: { workspace_id: "ws-a", recovery_generation: "gen-1" },
};

describe("isCacheableReadQueryKey", () => {
  test("accepts read-only mail views and rejects auth, drafts, and previews", () => {
    for (const key of [
      ["now", "all"],
      ["mailbox", { lens_kind: "inbox" }],
      ["thread", "t-1"],
      ["threads", "t-1"],
      ["messages-mode", "list"],
      ["people", "p-1"],
      ["todos", "runway"],
      ["updates", "digest"],
      ["reading", "edition", "all"],
      ["records", "ledger"],
    ]) {
      expect(isCacheableReadQueryKey(key)).toBe(true);
    }

    for (const key of [
      ["drafts"],
      ["send-outcome", "op-1"],
      ["auth-session", "s-1"],
      ["llm-config"],
      ["reading", "unsubscribe-preview", "a", "b"],
      ["reading", "let-go-all", "t-1"],
      [],
    ]) {
      expect(isCacheableReadQueryKey(key)).toBe(false);
    }
  });
});

describe("OfflineReadCache", () => {
  test("enforces 30-day TTL and 200-entry LRU eviction", async () => {
    let clock = 1_000_000;
    const idb = createFakeIdbFactory();
    const cache = new OfflineReadCache({
      idb,
      maxEntries: 200,
      ttlMs: OFFLINE_CACHE_TTL_MS,
      now: () => clock,
    });

    await cache.put(bindingA, ["thread", "expired"], { subject: "old" }, clock);
    clock += OFFLINE_CACHE_TTL_MS + 1_000;

    await Array.from({ length: 205 }, (_, i) => i).reduce<Promise<void>>(
      (chain, i) =>
        chain.then(() => {
          clock += 10;
          return cache.put(bindingA, ["thread", `t-${i}`], { index: i }, clock);
        }),
      Promise.resolve(),
    );

    const retained = await cache.list(bindingA);
    expect(retained).toHaveLength(200);
    const ids = new Set(retained.map((entry) => entry.queryKey[1]));
    expect(ids.has("expired")).toBe(false);
    for (let i = 0; i < 5; i += 1) {
      expect(ids.has(`t-${i}`)).toBe(false);
    }
    expect(ids.has("t-5")).toBe(true);
    expect(ids.has("t-204")).toBe(true);
  });

  test("isolates entries by target, workspace_id, and recovery_generation", async () => {
    const idb = createFakeIdbFactory();
    const cache = new OfflineReadCache({ idb });

    await cache.put(bindingA, ["now", "all"], { count: 1 });
    await cache.put(bindingB, ["now", "all"], { count: 2 });
    await cache.put(bindingOtherHost, ["now", "all"], { count: 3 });

    const clientA = new QueryClient();
    const hydratedA = await cache.hydrate(clientA, bindingA);
    expect(hydratedA).toBe(1);
    expect(clientA.getQueryData(["now", "all"])).toEqual({ count: 1 });

    const clientB = new QueryClient();
    const hydratedB = await cache.hydrate(clientB, bindingB);
    expect(hydratedB).toBe(1);
    expect(clientB.getQueryData(["now", "all"])).toEqual({ count: 2 });

    const clientOther = new QueryClient();
    const hydratedOther = await cache.hydrate(clientOther, bindingOtherHost);
    expect(hydratedOther).toBe(1);
    expect(clientOther.getQueryData(["now", "all"])).toEqual({ count: 3 });

    await cache.clear();
    expect(await cache.list(bindingA)).toHaveLength(0);
    expect(await cache.list(bindingB)).toHaveLength(0);
  });
});
