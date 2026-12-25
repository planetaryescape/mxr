import { useRouter } from "@tanstack/react-router";
import { useCallback, useEffect, useRef } from "react";

import { PageEmpty, PageError } from "@/components/PageParts";
import { Button } from "@/components/ui/button";
import { useDaemonDown } from "@/lib/daemonAvailability";
import { isPageCodeError } from "@/lib/pageCode";

export function RouteError({ error, reset }: { error: unknown; reset: () => void }) {
  const router = useRouter();
  const daemonDown = useDaemonDown();
  const missingCode = isPageCodeError(error);
  const wasDown = useRef(false);
  const retry = useCallback(() => {
    void router.invalidate().finally(reset);
  }, [reset, router]);
  useEffect(() => {
    if (daemonDown) {
      wasDown.current = true;
    } else if (wasDown.current) {
      wasDown.current = false;
      retry();
    }
  }, [daemonDown, retry]);
  if (!missingCode) return <PageError framed error={error} onRetry={retry} />;
  return (
    <PageEmpty
      framed
      title={daemonDown ? "This opens when mxr is back" : "This page didn't load"}
      body={
        daemonDown
          ? "mxr isn't running, and this page wasn't open before it stopped. Nothing is lost."
          : "mxr may have been updated since you opened it. Reload to get the new version."
      }
      action={
        daemonDown ? undefined : (
          <Button size="sm" variant="secondary" onClick={() => window.location.reload()}>
            Reload
          </Button>
        )
      }
    />
  );
}
