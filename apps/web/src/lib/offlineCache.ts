import type { QueryClient } from "@tanstack/react-query";

import type { WorkspaceBinding } from "./workspaceOwner";

export const OFFLINE_CACHE_DB_NAME = "mxr-offline-read-cache-v1";
export const OFFLINE_CACHE_STORE_NAME = "queries";
export const OFFLINE_CACHE_TTL_MS = 30 * 24 * 60 * 60 * 1_000;
export const OFFLINE_CACHE_MAX_ENTRIES = 200;

const LAST_WORKSPACE_STORAGE_KEY = "mxr.offlineCache.lastWorkspace";

const CACHEABLE_ROOT_KEYS = new Set([
  "now",
  "mailbox",
  "thread",
  "threads",
  "messages-mode",
  "people",
  "todos",
  "updates",
  "reading",
  "records",
]);

const EXCLUDED_SUB_KEYS = new Set(["unsubscribe-preview", "let-go-all"]);

export interface OfflineCacheRecord {
  id: string;
  scope: string;
  queryKey: readonly unknown[];
  data: unknown;
  updatedAt: number;
  lastAccessedAt: number;
}

export interface OfflineReadCacheOptions {
  idb?: IDBFactory | null;
  dbName?: string;
  maxEntries?: number;
  ttlMs?: number;
  now?: () => number;
}

export function isCacheableReadQueryKey(queryKey: readonly unknown[]): boolean {
  if (queryKey.length === 0 || typeof queryKey[0] !== "string") return false;
  if (!CACHEABLE_ROOT_KEYS.has(queryKey[0])) return false;
  if (typeof queryKey[1] === "string" && EXCLUDED_SUB_KEYS.has(queryKey[1])) return false;
  return true;
}

export function workspaceScopeKey(binding: WorkspaceBinding): string {
  return `${binding.target}::${binding.workspace.workspace_id}::${binding.workspace.recovery_generation}`;
}

function stableNormalize(value: unknown): unknown {
  if (Array.isArray(value)) return value.map(stableNormalize);
  if (value && typeof value === "object") {
    const record = value as Record<string, unknown>;
    const normalized: Record<string, unknown> = {};
    for (const key of Object.keys(record).toSorted()) {
      const entry = record[key];
      if (entry !== undefined) normalized[key] = stableNormalize(entry);
    }
    return normalized;
  }
  return value;
}

export function serializeQueryKey(queryKey: readonly unknown[]): string | null {
  try {
    return JSON.stringify(stableNormalize(queryKey));
  } catch {
    return null;
  }
}

function safeLocalStorage(): Storage | null {
  if (typeof window === "undefined") return null;
  try {
    return window.localStorage ?? null;
  } catch {
    return null;
  }
}

export function rememberOfflineWorkspace(binding: WorkspaceBinding): void {
  const storage = safeLocalStorage();
  if (!storage) return;
  try {
    storage.setItem(
      LAST_WORKSPACE_STORAGE_KEY,
      JSON.stringify({
        target: binding.target,
        workspace_id: binding.workspace.workspace_id,
        recovery_generation: binding.workspace.recovery_generation,
      }),
    );
  } catch {}
}

export function readRememberedOfflineWorkspace(target: string): WorkspaceBinding | undefined {
  const storage = safeLocalStorage();
  if (!storage) return undefined;
  try {
    const raw = storage.getItem(LAST_WORKSPACE_STORAGE_KEY);
    if (!raw) return undefined;
    const parsed: unknown = JSON.parse(raw);
    if (!parsed || typeof parsed !== "object") return undefined;
    const candidate = parsed as Record<string, unknown>;
    if (
      candidate.target !== target ||
      typeof candidate.workspace_id !== "string" ||
      typeof candidate.recovery_generation !== "string"
    ) {
      return undefined;
    }
    return {
      target: candidate.target,
      workspace: {
        workspace_id: candidate.workspace_id,
        recovery_generation: candidate.recovery_generation,
      },
    };
  } catch {
    return undefined;
  }
}

export function clearRememberedOfflineWorkspace(): void {
  const storage = safeLocalStorage();
  if (!storage) return;
  try {
    storage.removeItem(LAST_WORKSPACE_STORAGE_KEY);
  } catch {}
}

function requestToPromise<T>(request: IDBRequest<T>): Promise<T> {
  return new Promise<T>((resolve, reject) => {
    request.addEventListener("success", () => resolve(request.result), { once: true });
    request.addEventListener(
      "error",
      () => reject(request.error ?? new Error("IndexedDB request failed")),
      { once: true },
    );
  });
}

function transactionDone(tx: IDBTransaction): Promise<void> {
  return new Promise<void>((resolve, reject) => {
    tx.addEventListener("complete", () => resolve(), { once: true });
    tx.addEventListener(
      "error",
      () => reject(tx.error ?? new Error("IndexedDB transaction failed")),
      { once: true },
    );
    tx.addEventListener(
      "abort",
      () => reject(tx.error ?? new Error("IndexedDB transaction aborted")),
      { once: true },
    );
  });
}

export class OfflineReadCache {
  private readonly idbOverride: IDBFactory | null | undefined;
  private readonly dbName: string;
  private readonly maxEntries: number;
  private readonly ttlMs: number;
  private readonly now: () => number;
  private dbPromise: Promise<IDBDatabase | null> | null = null;
  private hydratingCount = 0;
  private readonly meta = new Map<string, { updatedAt: number; lastAccessedAt: number }>();

  constructor(options: OfflineReadCacheOptions = {}) {
    this.idbOverride = options.idb;
    this.dbName = options.dbName ?? OFFLINE_CACHE_DB_NAME;
    this.maxEntries = options.maxEntries ?? OFFLINE_CACHE_MAX_ENTRIES;
    this.ttlMs = options.ttlMs ?? OFFLINE_CACHE_TTL_MS;
    this.now = options.now ?? (() => Date.now());
  }

  isHydrating(): boolean {
    return this.hydratingCount > 0;
  }

  private resolveIdb(): IDBFactory | null {
    if (this.idbOverride !== undefined) return this.idbOverride;
    if (typeof indexedDB === "undefined") return null;
    return indexedDB;
  }

  private openDb(): Promise<IDBDatabase | null> {
    const factory = this.resolveIdb();
    if (!factory) return Promise.resolve(null);
    this.dbPromise ??= new Promise<IDBDatabase | null>((resolve) => {
      try {
        const request = factory.open(this.dbName, 1);
        request.addEventListener(
          "upgradeneeded",
          () => {
            const db = request.result;
            if (!db.objectStoreNames.contains(OFFLINE_CACHE_STORE_NAME)) {
              const store = db.createObjectStore(OFFLINE_CACHE_STORE_NAME, { keyPath: "id" });
              store.createIndex("by_scope", "scope", { unique: false });
              store.createIndex("by_lastAccessedAt", "lastAccessedAt", { unique: false });
            }
          },
          { once: true },
        );
        request.addEventListener(
          "success",
          () => {
            const db = request.result;
            db.addEventListener(
              "versionchange",
              () => {
                db.close();
                this.dbPromise = null;
              },
              { once: true },
            );
            resolve(db);
          },
          { once: true },
        );
        request.addEventListener(
          "error",
          () => {
            this.dbPromise = null;
            resolve(null);
          },
          { once: true },
        );
      } catch {
        this.dbPromise = null;
        resolve(null);
      }
    });
    return this.dbPromise;
  }

  async put(
    binding: WorkspaceBinding,
    queryKey: readonly unknown[],
    data: unknown,
    updatedAt?: number,
  ): Promise<void> {
    if (data === undefined || !isCacheableReadQueryKey(queryKey)) return;
    const serializedKey = serializeQueryKey(queryKey);
    if (!serializedKey) return;
    const db = await this.openDb();
    if (!db) return;

    const now = this.now();
    const scope = workspaceScopeKey(binding);
    const record: OfflineCacheRecord = {
      id: `${scope}::${serializedKey}`,
      scope,
      queryKey,
      data,
      updatedAt: updatedAt ?? now,
      lastAccessedAt: now,
    };

    try {
      const tx = db.transaction(OFFLINE_CACHE_STORE_NAME, "readwrite");
      const done = transactionDone(tx);
      const store = tx.objectStore(OFFLINE_CACHE_STORE_NAME);
      await requestToPromise(store.put(record));
      this.meta.set(record.id, {
        updatedAt: record.updatedAt,
        lastAccessedAt: record.lastAccessedAt,
      });
      if (this.meta.size > this.maxEntries) {
        const minUpdatedAt = now - this.ttlMs;
        const retained: Array<[string, number]> = [];
        for (const [id, info] of this.meta) {
          if (info.updatedAt < minUpdatedAt) {
            store.delete(id);
            this.meta.delete(id);
          } else {
            retained.push([id, info.lastAccessedAt]);
          }
        }
        if (retained.length > this.maxEntries) {
          retained.sort((a, b) => a[1] - b[1]);
          const overflow = retained.length - this.maxEntries;
          for (const [victimId] of retained.slice(0, overflow)) {
            store.delete(victimId);
            this.meta.delete(victimId);
          }
        }
      }
      await done;
    } catch {}
  }

  async list(binding: WorkspaceBinding): Promise<OfflineCacheRecord[]> {
    const db = await this.openDb();
    if (!db) return [];
    const scope = workspaceScopeKey(binding);
    const minUpdatedAt = this.now() - this.ttlMs;
    try {
      const tx = db.transaction(OFFLINE_CACHE_STORE_NAME, "readonly");
      const done = transactionDone(tx);
      const store = tx.objectStore(OFFLINE_CACHE_STORE_NAME);
      const all = (await requestToPromise(store.getAll())) as OfflineCacheRecord[];
      await done;
      return all.filter(
        (entry) =>
          entry.scope === scope &&
          entry.updatedAt >= minUpdatedAt &&
          isCacheableReadQueryKey(entry.queryKey),
      );
    } catch {
      return [];
    }
  }

  async hydrate(queryClient: QueryClient, binding: WorkspaceBinding): Promise<number> {
    const db = await this.openDb();
    if (!db) return 0;
    const scope = workspaceScopeKey(binding);
    const now = this.now();
    const minUpdatedAt = now - this.ttlMs;

    let matching: OfflineCacheRecord[] = [];
    const expiredIds: string[] = [];
    try {
      const tx = db.transaction(OFFLINE_CACHE_STORE_NAME, "readonly");
      const done = transactionDone(tx);
      const store = tx.objectStore(OFFLINE_CACHE_STORE_NAME);
      const all = (await requestToPromise(store.getAll())) as OfflineCacheRecord[];
      await done;
      this.meta.clear();
      for (const entry of all) {
        if (entry.updatedAt < minUpdatedAt) {
          expiredIds.push(entry.id);
        } else {
          this.meta.set(entry.id, {
            updatedAt: entry.updatedAt,
            lastAccessedAt: entry.lastAccessedAt,
          });
          if (entry.scope === scope && isCacheableReadQueryKey(entry.queryKey)) {
            matching.push(entry);
          }
        }
      }
    } catch {
      return 0;
    }

    matching.sort((a, b) => b.lastAccessedAt - a.lastAccessedAt);
    matching = matching.slice(0, this.maxEntries);

    const touched: OfflineCacheRecord[] = [];
    let hydrated = 0;
    this.hydratingCount += 1;
    try {
      for (const entry of matching) {
        if (queryClient.getQueryData(entry.queryKey) === undefined) {
          queryClient.setQueryData(entry.queryKey, entry.data, { updatedAt: entry.updatedAt });
          hydrated += 1;
          touched.push({ ...entry, lastAccessedAt: now });
        }
      }
    } finally {
      this.hydratingCount -= 1;
    }

    if (expiredIds.length > 0 || touched.length > 0) {
      try {
        const tx = db.transaction(OFFLINE_CACHE_STORE_NAME, "readwrite");
        const done = transactionDone(tx);
        const store = tx.objectStore(OFFLINE_CACHE_STORE_NAME);
        for (const id of expiredIds) store.delete(id);
        for (const entry of touched) store.put(entry);
        await done;
      } catch {}
    }

    return hydrated;
  }

  async clear(): Promise<void> {
    clearRememberedOfflineWorkspace();
    this.meta.clear();
    const db = await this.openDb();
    if (!db) return;
    try {
      const tx = db.transaction(OFFLINE_CACHE_STORE_NAME, "readwrite");
      const done = transactionDone(tx);
      tx.objectStore(OFFLINE_CACHE_STORE_NAME).clear();
      await done;
    } catch {}
  }
}

export const offlineReadCache = new OfflineReadCache();

export function clearOfflineReadCache(): Promise<void> {
  return offlineReadCache.clear();
}
