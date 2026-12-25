import { QueryCache, QueryClient } from "@tanstack/react-query";

import { BridgeRequestError, DaemonUnavailableError, UnauthorizedError } from "@/api/client";
import {
  isCacheableReadQueryKey,
  offlineReadCache,
  readRememberedOfflineWorkspace,
  rememberOfflineWorkspace,
  workspaceScopeKey,
  type OfflineReadCache,
} from "@/lib/offlineCache";
import { getBridgeBaseUrl } from "@/lib/tokenStorage";
import { selectedWorkspace, type WorkspaceBinding } from "@/lib/workspaceOwner";

export interface QueryClientOptions {
  onUnauthorized?: () => void;
  offlineCache?: OfflineReadCache;
  persistOfflineCache?: boolean;
  offlineFlushDelayMs?: number;
}

let activeClient: QueryClient | null = null;

export function setActiveQueryClient(client: QueryClient): void {
  activeClient = client;
}

export function getActiveQueryClient(): QueryClient | null {
  return activeClient;
}

export function shouldRetryQuery(failureCount: number, err: unknown): boolean {
  if (err instanceof UnauthorizedError) return false;
  if (err instanceof BridgeRequestError && err.code === "offline_not_cached") return false;
  if (
    err instanceof BridgeRequestError &&
    err.status >= 400 &&
    err.status < 500 &&
    err.status !== 408 &&
    err.status !== 429
  ) {
    return false;
  }
  return failureCount < 2;
}

export function hydrateOfflineCacheForWorkspace(
  client: QueryClient,
  binding: WorkspaceBinding,
  cache: OfflineReadCache = offlineReadCache,
): Promise<number> {
  return cache.hydrate(client, binding);
}

function scheduleIdle(fn: () => void): void {
  if (typeof window !== "undefined" && typeof window.requestIdleCallback === "function") {
    window.requestIdleCallback(() => fn(), { timeout: 1_000 });
    return;
  }
  setTimeout(fn, 0);
}

export function createQueryClient(options: QueryClientOptions = {}): QueryClient {
  const client = new QueryClient({
    queryCache: new QueryCache({
      onError: (err) => {
        if (err instanceof UnauthorizedError) options.onUnauthorized?.();
      },
    }),
    defaultOptions: {
      queries: {
        networkMode: "offlineFirst",
        staleTime: 30_000,
        gcTime: 5 * 60_000,
        refetchOnWindowFocus: false,
        retry: shouldRetryQuery,
      },
      mutations: {
        retry: false,
        networkMode: "always",
      },
    },
  });

  client.getQueryCache().subscribe((event) => {
    if (event.type !== "updated" || event.action.type !== "pause") return;
    if (event.query.state.data !== undefined) return;
    event.query.setState({ status: "error", error: new DaemonUnavailableError() });
  });

  if (options.persistOfflineCache !== false) {
    const cache = options.offlineCache ?? offlineReadCache;
    const flushDelayMs = options.offlineFlushDelayMs ?? 1_500;
    const initialBinding =
      selectedWorkspace() ?? readRememberedOfflineWorkspace(getBridgeBaseUrl());
    let hydratedScope = initialBinding ? workspaceScopeKey(initialBinding) : undefined;
    let rememberedScope: string | undefined;

    if (initialBinding) {
      void cache.hydrate(client, initialBinding);
    }

    type PendingWrite = {
      binding: WorkspaceBinding;
      queryKey: readonly unknown[];
      data: unknown;
      updatedAt: number;
    };
    const pendingWrites = new Map<string, PendingWrite>();
    let pendingClear = false;
    let flushTimer: ReturnType<typeof setTimeout> | undefined;
    let draining = false;

    const drainNext = () => {
      if (draining) return;
      if (!pendingClear && pendingWrites.size === 0) return;
      draining = true;

      const step = async () => {
        try {
          if (pendingClear) {
            pendingClear = false;
            await cache.clear();
            const first = pendingWrites.values().next().value;
            if (first) rememberOfflineWorkspace(first.binding);
          }
          const nextEntry = pendingWrites.entries().next().value;
          if (!nextEntry) return;
          const [key, item] = nextEntry;
          pendingWrites.delete(key);
          await cache.put(item.binding, item.queryKey, item.data, item.updatedAt);
        } finally {
          draining = false;
          if (flushTimer === undefined && (pendingClear || pendingWrites.size > 0)) {
            scheduleIdle(drainNext);
          }
        }
      };

      void step();
    };

    const flushPendingWrites = () => {
      flushTimer = undefined;
      if (flushDelayMs === 0) {
        drainNext();
      } else {
        scheduleIdle(drainNext);
      }
    };

    const scheduleFlush = () => {
      if (flushTimer !== undefined) clearTimeout(flushTimer);
      flushTimer = setTimeout(flushPendingWrites, flushDelayMs);
    };

    if (typeof window !== "undefined") {
      const flushNow = () => {
        if (flushTimer !== undefined) {
          clearTimeout(flushTimer);
          flushTimer = undefined;
        }
        drainNext();
      };
      window.addEventListener("pagehide", flushNow);
      if (typeof document !== "undefined") {
        document.addEventListener("visibilitychange", () => {
          if (document.visibilityState === "hidden") flushNow();
        });
      }
    }

    client.getQueryCache().subscribe((event) => {
      if (cache.isHydrating()) return;
      if (event.type !== "updated" || event.action.type !== "success") return;
      const query = event.query;
      if (query.state.data === undefined) return;
      if (query.meta?.keepThroughGaps === true || query.meta?.noOfflineCache === true) return;
      if (!isCacheableReadQueryKey(query.queryKey)) return;

      const binding = selectedWorkspace();
      if (!binding) return;

      const activeScope = workspaceScopeKey(binding);
      if (hydratedScope && hydratedScope !== activeScope) {
        hydratedScope = activeScope;
        rememberedScope = activeScope;
        rememberOfflineWorkspace(binding);
        pendingWrites.clear();
        pendingClear = true;
      } else {
        hydratedScope = activeScope;
        if (rememberedScope !== activeScope) {
          rememberedScope = activeScope;
          rememberOfflineWorkspace(binding);
        }
      }

      pendingWrites.set(query.queryHash, {
        binding,
        queryKey: query.queryKey,
        data: query.state.data,
        updatedAt: query.state.dataUpdatedAt || Date.now(),
      });
      scheduleFlush();
    });
  }

  return client;
}
