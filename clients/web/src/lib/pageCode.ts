import type { QueryClient } from "@tanstack/react-query";
import type { AnyRouter } from "@tanstack/react-router";

import { probeDaemon } from "@/lib/daemonAvailability";

const WARM_AFTER_MS = 2_500;
const QUIET_MS = 200;
const FIRST_DATA_LATEST_MS = 6_000;

export function keepPageOnMissingCode(): () => void {
  const onError = (event: Event) => {
    const { payload } = event as Event & { payload?: unknown };
    if (!(payload instanceof Error)) return;
    payload.name = "PageCodeError";
    payload.message = "This page has not loaded yet";
    void probeDaemon();
  };
  window.addEventListener("vite:preloadError", onError);
  return () => window.removeEventListener("vite:preloadError", onError);
}

export function isPageCodeError(error: unknown): boolean {
  return error instanceof Error && error.name === "PageCodeError";
}

export const whenIdle = (run: () => void) =>
  typeof window.requestIdleCallback === "function"
    ? window.requestIdleCallback(run, { timeout: 5_000 })
    : window.setTimeout(run, 50);

export function afterFirstData(
  router: AnyRouter,
  queryClient: QueryClient,
  run: () => void,
): () => void {
  let quiet: ReturnType<typeof setTimeout> | undefined;
  const stop = () => {
    clearTimeout(quiet);
    clearTimeout(latest);
    offQueries();
    offRouter();
  };
  const finish = () => {
    stop();
    whenIdle(run);
  };
  const check = () => {
    clearTimeout(quiet);
    if (router.state.status !== "idle" || queryClient.isFetching() > 0) return;
    quiet = setTimeout(finish, QUIET_MS);
  };
  const latest = setTimeout(finish, FIRST_DATA_LATEST_MS);
  const offQueries = queryClient.getQueryCache().subscribe(check);
  const offRouter = router.subscribe("onRendered", check);
  check();
  return stop;
}

export function warmPageCode(router: AnyRouter, queryClient: QueryClient): () => void {
  let stopped = false;
  const routes = Object.values(router.routesById);
  const next = () => {
    const route = routes.shift();
    if (stopped || !route) return;
    void Promise.resolve(router.loadRouteChunk(route))
      .catch(() => undefined)
      .then(() => whenIdle(next));
  };
  let cancelWait: (() => void) | undefined;
  const timer = window.setTimeout(() => {
    cancelWait = afterFirstData(router, queryClient, next);
  }, WARM_AFTER_MS);
  return () => {
    stopped = true;
    window.clearTimeout(timer);
    cancelWait?.();
  };
}
