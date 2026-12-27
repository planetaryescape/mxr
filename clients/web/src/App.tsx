import { QueryClientProvider } from "@tanstack/react-query";
import { ReactQueryDevtools } from "@tanstack/react-query-devtools";
import { RouterProvider, createRouter, useRouterState } from "@tanstack/react-router";
import { useEffect } from "react";

import { RouteError } from "@/components/RouteError";
import { Toaster } from "@/components/ui/sonner";
import { TooltipProvider } from "@/components/ui/tooltip";
import { AccountIdentitiesProvider } from "@/features/accounts/useAccountIdentities";
import { ParcelsProvider } from "@/features/deliveries/useParcels";
import { useConnectionStatusBootstrap } from "@/hooks/useConnectionStatus";
import { useDaemonEventInvalidation } from "@/hooks/useDaemonEventInvalidation";
import { useProtocolCompatibilityBootstrap } from "@/hooks/useProtocolCompatibility";
import { startDaemonAvailability } from "@/lib/daemonAvailability";
import { keepPageOnMissingCode, warmPageCode } from "@/lib/pageCode";
import { createQueryClient, setActiveQueryClient } from "@/lib/queryClient";
import { scheduleActionCatalog } from "@/lib/actions/servedKeymap";
import { daemonEvents } from "@/lib/ws";
import { routeTree } from "@/routeTree.gen";
import { clearOfflineReadCache } from "@/lib/offlineCache";
import { clearOfflineMail } from "@/pwa/offlineReads";

const queryClient = createQueryClient({
  onUnauthorized: () => {
    clearOfflineMail();
    void clearOfflineReadCache();
    const target = "/settings/token?reason=expired";
    if (window.location.pathname + window.location.search !== target) {
      window.location.assign(target);
    }
  },
});
setActiveQueryClient(queryClient);

const router = createRouter({
  routeTree,
  defaultPreload: "intent",
  defaultPreloadStaleTime: 0,
  context: { queryClient },
  defaultErrorComponent: RouteError,
});

keepPageOnMissingCode();

declare module "@tanstack/react-router" {
  interface Register {
    router: typeof router;
  }
}

export default function App() {
  const toastPosition = useRouterState({
    router,
    select: (state) =>
      state.location.pathname === "/focus" && window.innerWidth < 768 ? "top-right" : "bottom-left",
  });

  return (
    <QueryClientProvider client={queryClient}>
      <AccountIdentitiesProvider>
        <TooltipProvider delayDuration={300}>
          <RealtimeBootstrap />
          <ParcelsProvider>
            <RouterProvider router={router} />
          </ParcelsProvider>
          <Toaster position={toastPosition} />
          {/* Opt-in: the floating button covers the reader's corner in normal dev use. */}
          {import.meta.env.DEV && import.meta.env.VITE_MXR_DEVTOOLS === "1" ? (
            <ReactQueryDevtools buttonPosition="bottom-left" />
          ) : null}
        </TooltipProvider>
      </AccountIdentitiesProvider>
    </QueryClientProvider>
  );
}

function RealtimeBootstrap() {
  useConnectionStatusBootstrap();
  useProtocolCompatibilityBootstrap();
  useDaemonEventInvalidation();
  useEffect(() => {
    void scheduleActionCatalog();
  }, []);
  useEffect(() => startDaemonAvailability(queryClient), []);
  useEffect(() => warmPageCode(router, queryClient), []);
  useEffect(() => {
    daemonEvents.start();
    return () => daemonEvents.stop();
  }, []);
  return null;
}
