import { onlineManager } from "@tanstack/react-query";
import { afterEach, describe, expect, test, vi } from "vitest";

import { OfflineReadCache } from "./offlineCache";
import { createFakeIdbFactory } from "./offlineCacheTestIdb";
import { createQueryClient } from "./queryClient";
import { observeWorkspace, resetWorkspaceOwnerForTest } from "./workspaceOwner";

describe("mutations while the daemon is down", () => {
  test("a scoped mutation runs (and fails) at once instead of waiting to replay", async () => {
    const client = createQueryClient({ persistOfflineCache: false });
    onlineManager.setOnline(false);
    try {
      let calls = 0;
      const mutation = client.getMutationCache().build(client, {
        scope: { id: "notification-chimes" },
        mutationFn: async () => {
          calls += 1;
          throw new Error("Couldn't reach mxr's daemon.");
        },
      });
      await expect(mutation.execute(undefined)).rejects.toThrow("Couldn't reach");
      expect(calls).toBe(1);
      expect(mutation.state.isPaused).toBe(false);
    } finally {
      onlineManager.setOnline(true);
    }
  });
});

describe("offline read cache hydration", () => {
  afterEach(() => {
    resetWorkspaceOwnerForTest();
    window.localStorage.clear();
  });

  test("persists cacheable read views and hydrates them on a fresh offline client", async () => {
    const idb = createFakeIdbFactory();
    const cache = new OfflineReadCache({ idb });
    const target = window.location.origin;

    observeWorkspace({
      target,
      workspace: { workspace_id: "ws-offline", recovery_generation: "gen-1" },
    });

    const onlineClient = createQueryClient({ offlineCache: cache, offlineFlushDelayMs: 0 });
    onlineClient.setQueryData(["now", "all"], { items: [{ id: "m-1" }] });
    onlineClient.setQueryData(["thread", "t-9"], { subject: "Cached thread" });
    onlineClient.setQueryData(["drafts"], [{ id: "secret-draft" }]);

    await vi.waitFor(async () => {
      const entries = await cache.list({
        target,
        workspace: { workspace_id: "ws-offline", recovery_generation: "gen-1" },
      });
      expect(entries).toHaveLength(2);
    });

    resetWorkspaceOwnerForTest();
    onlineManager.setOnline(false);
    try {
      const offlineClient = createQueryClient({ offlineCache: cache });
      await vi.waitFor(() => {
        expect(offlineClient.getQueryData(["now", "all"])).toEqual({ items: [{ id: "m-1" }] });
        expect(offlineClient.getQueryData(["thread", "t-9"])).toEqual({ subject: "Cached thread" });
      });
      expect(offlineClient.getQueryData(["drafts"])).toBeUndefined();
    } finally {
      onlineManager.setOnline(true);
    }
  });
});
