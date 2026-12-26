import { onlineManager, QueryObserver } from "@tanstack/react-query";
import { afterEach, expect, test } from "vitest";

import { DaemonUnavailableError } from "@/api/client";

import { createQueryClient } from "./queryClient";

afterEach(() => onlineManager.setOnline(true));

async function settle() {
  await new Promise((resolve) => setTimeout(resolve, 20));
}

test("a page that never loaded says mxr is not running, then fills in when it is back", async () => {
  const client = createQueryClient({ persistOfflineCache: false });
  let running = false;
  client.mount();
  const observer = new QueryObserver<string>(client, {
    queryKey: ["drafts"],
    retry: 2,
    retryDelay: 1,
    queryFn: () =>
      running ? Promise.resolve("three drafts") : Promise.reject(new DaemonUnavailableError()),
  });
  const stop = observer.subscribe(() => undefined);
  onlineManager.setOnline(false);
  await settle();
  expect(observer.getCurrentResult().status).toBe("error");
  expect(observer.getCurrentResult().error).toBeInstanceOf(DaemonUnavailableError);

  running = true;
  onlineManager.setOnline(true);
  await settle();
  expect(observer.getCurrentResult().data).toBe("three drafts");
  expect(observer.getCurrentResult().error).toBeNull();
  stop();
  client.unmount();
});

test("a page that already has its list keeps it when mxr stops", async () => {
  const client = createQueryClient({ persistOfflineCache: false });
  client.mount();
  client.setQueryData(["drafts"], "three drafts");
  const observer = new QueryObserver<string>(client, {
    queryKey: ["drafts"],
    staleTime: 0,
    retry: 2,
    retryDelay: 1,
    queryFn: () => Promise.reject(new DaemonUnavailableError()),
  });
  const stop = observer.subscribe(() => undefined);
  onlineManager.setOnline(false);
  await settle();
  expect(observer.getCurrentResult().data).toBe("three drafts");
  expect(observer.getCurrentResult().status).toBe("success");
  stop();
  client.unmount();
});
