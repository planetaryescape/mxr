import type { AnyRouter } from "@tanstack/react-router";

import { probeDaemon } from "@/lib/daemonAvailability";

const WARM_AFTER_MS = 2_500;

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

const whenIdle = (run: () => void) =>
  typeof window.requestIdleCallback === "function"
    ? window.requestIdleCallback(run, { timeout: 5_000 })
    : window.setTimeout(run, 50);

export function warmPageCode(router: AnyRouter): () => void {
  let stopped = false;
  const routes = Object.values(router.routesById);
  const next = () => {
    const route = routes.shift();
    if (stopped || !route) return;
    void Promise.resolve(router.loadRouteChunk(route))
      .catch(() => undefined)
      .then(() => whenIdle(next));
  };
  const timer = window.setTimeout(() => whenIdle(next), WARM_AFTER_MS);
  return () => {
    stopped = true;
    window.clearTimeout(timer);
  };
}
