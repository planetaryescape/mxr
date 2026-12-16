import { QueryCache, QueryClient } from "@tanstack/react-query";

import { BridgeRequestError, UnauthorizedError } from "@/api/client";
import {
  isCacheableReadQueryKey,
  offlineReadCache,
  readRememberedOfflineWorkspace,
  rememberOfflineWorkspace,
  serializeQueryKey,
  workspaceScopeKey,
  type OfflineReadCache,
} from "@/lib/offlineCache";
import { getBridgeBaseUrl } from "@/lib/tokenStorage";
import { selectedWorkspace, type WorkspaceBinding } from "@/lib/workspaceOwner";

export interface QueryClientOptions {
  onUnauthorized?: () => void;
  offlineCache?: OfflineReadCache;
  persistOfflineCache?: boolean;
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

  if (options.persistOfflineCache !== false) {
    const cache = options.offlineCache ?? offlineReadCache;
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

    const flushPendingWrites = () => {
      flushTimer = undefined;
      const shouldClear = pendingClear;
      pendingClear = false;
      const batch = [...pendingWrites.values()];
      pendingWrites.clear();
      if (!shouldClear && batch.length === 0) return;

      void (async () => {
        if (shouldClear) {
          await cache.clear();
          const nextBinding = batch[0]?.binding;
          if (nextBinding) {
            rememberOfflineWorkspace(nextBinding);
          }
        }
        await Promise.all(
          batch.map((item) => cache.put(item.binding, item.queryKey, item.data, item.updatedAt)),
        );
      })();
    };

    const scheduleFlush = () => {
      if (flushTimer !== undefined) return;
      flushTimer = setTimeout(flushPendingWrites, 200);
    };

    client.getQueryCache().subscribe((event) => {
      if (cache.isHydrating()) return;
      if (event.type !== "updated" || event.action.type !== "success") return;
      const query = event.query;
      if (query.state.data === undefined) return;
      if (query.meta?.keepThroughGaps === true || query.meta?.noOfflineCache === true) return;
      if (!isCacheableReadQueryKey(query.queryKey)) return;

      const binding = selectedWorkspace();
      if (!binding) return;

      const keyId = serializeQueryKey(query.queryKey);
      if (!keyId) return;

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

      pendingWrites.set(keyId, {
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
