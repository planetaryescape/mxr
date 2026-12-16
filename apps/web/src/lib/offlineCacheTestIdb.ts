import type { OfflineCacheRecord } from "./offlineCache";

function makeRequest<T>(executor: () => T): IDBRequest<T> {
  const target = new EventTarget();
  const req = target as unknown as {
    result: T;
    error: DOMException | null;
  };
  req.error = null;

  queueMicrotask(() => {
    try {
      req.result = executor();
      target.dispatchEvent(new Event("success"));
    } catch (err) {
      req.error = err as DOMException;
      target.dispatchEvent(new Event("error"));
    }
  });
  return target as unknown as IDBRequest<T>;
}

export function createFakeIdbFactory(): IDBFactory {
  const databases = new Map<string, Map<string, Map<string, OfflineCacheRecord>>>();

  return {
    open(name: string) {
      const openTarget = new EventTarget();
      const openReq = openTarget as unknown as {
        result: IDBDatabase;
        error: DOMException | null;
      };
      openReq.error = null;

      queueMicrotask(() => {
        let stores = databases.get(name);
        const needsUpgrade = !stores;
        if (!stores) {
          stores = new Map();
          databases.set(name, stores);
        }

        const dbTarget = new EventTarget();
        const db = Object.assign(dbTarget, {
          objectStoreNames: {
            contains: (storeName: string) => stores.has(storeName),
          },
          createObjectStore: (storeName: string) => {
            if (!stores.has(storeName)) stores.set(storeName, new Map());
            return {
              createIndex: () => ({}),
            };
          },
          transaction: (storeName: string) => {
            const storeMap = stores.get(storeName)!;
            let pending = 0;
            let completeTimer: ReturnType<typeof setTimeout> | undefined;
            const txTarget = new EventTarget();

            function scheduleComplete() {
              if (completeTimer) clearTimeout(completeTimer);
              completeTimer = setTimeout(() => {
                if (pending === 0) {
                  txTarget.dispatchEvent(new Event("complete"));
                }
              }, 0);
            }

            const tx = Object.assign(txTarget, {
              error: null as DOMException | null,
              objectStore: () => ({
                put: (record: OfflineCacheRecord) => {
                  pending += 1;
                  if (completeTimer) clearTimeout(completeTimer);
                  return makeRequest(() => {
                    storeMap.set(record.id, structuredClone(record));
                    pending -= 1;
                    scheduleComplete();
                    return record.id;
                  });
                },
                getAll: () => {
                  pending += 1;
                  if (completeTimer) clearTimeout(completeTimer);
                  return makeRequest(() => {
                    const values = [...storeMap.values()].map((entry) => structuredClone(entry));
                    pending -= 1;
                    scheduleComplete();
                    return values;
                  });
                },
                delete: (key: string) => {
                  pending += 1;
                  if (completeTimer) clearTimeout(completeTimer);
                  return makeRequest(() => {
                    storeMap.delete(key);
                    pending -= 1;
                    scheduleComplete();
                    return undefined;
                  });
                },
                clear: () => {
                  pending += 1;
                  if (completeTimer) clearTimeout(completeTimer);
                  return makeRequest(() => {
                    storeMap.clear();
                    pending -= 1;
                    scheduleComplete();
                    return undefined;
                  });
                },
              }),
            });

            return tx as unknown as IDBTransaction;
          },
          close: () => {},
        }) as unknown as IDBDatabase;

        openReq.result = db;
        if (needsUpgrade) {
          openTarget.dispatchEvent(new Event("upgradeneeded"));
        }
        openTarget.dispatchEvent(new Event("success"));
      });

      return openTarget as unknown as IDBOpenDBRequest;
    },
  } as unknown as IDBFactory;
}
