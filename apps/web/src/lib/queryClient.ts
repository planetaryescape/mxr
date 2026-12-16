import { QueryCache, QueryClient } from "@tanstack/react-query";

import { BridgeRequestError, UnauthorizedError } from "@/api/client";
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

    if (initialBinding) {
      void cache.hydrate(client, initialBinding);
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
        void cache.clear().then(() => {
          rememberOfflineWorkspace(binding);
          return cache.put(
            binding,
            query.queryKey,
            query.state.data,
            query.state.dataUpdatedAt || Date.now(),
          );
        });
        return;
      }

      hydratedScope = activeScope;
      rememberOfflineWorkspace(binding);
      void cache.put(
        binding,
        query.queryKey,
        query.state.data,
        query.state.dataUpdatedAt || Date.now(),
      );
    });
  }

  return client;
}
