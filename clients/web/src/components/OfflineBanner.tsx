import { AlertTriangle, RefreshCw, WifiOff } from "lucide-react";
import { useEffect, useRef, useState, type ReactNode } from "react";

import { Button } from "@/components/ui/button";
import { useStartMxr } from "@/features/desktop/startMxr";
import { StartMxrButton } from "@/features/desktop/StartMxrButton";
import { copyCommand, START_COMMAND } from "@/lib/copyCommand";
import { formatTime } from "@/lib/format";
import { useDaemonDown } from "@/lib/daemonAvailability";
import { getBridgeBaseUrl } from "@/lib/tokenStorage";
import { cn } from "@/lib/utils";
import { useConnectionStore } from "@/state/connectionStore";

const STREAM_BANNER_DELAY_MS = 30_000;

function Banner({
  kind,
  role,
  icon,
  action,
  children,
}: {
  kind: string;
  role: "status" | "alert";
  icon: ReactNode;
  action?: ReactNode;
  children: ReactNode;
}) {
  return (
    <div
      data-offline-banner={kind}
      role={role}
      className="type-body flex w-full flex-wrap items-center gap-x-3 gap-y-1 border-b border-rule-soft bg-ink-lamp px-5 py-2 text-text-1"
    >
      <span aria-hidden className="shrink-0 text-cue">
        {icon}
      </span>
      <span className="min-w-0 flex-1">{children}</span>
      {action}
    </div>
  );
}

const FADE_OUT_MS = 120;

export function OfflineBanner() {
  const banner = useBannerContent();
  const present = banner !== null;
  const last = useRef<ReactNode>(null);
  if (banner) last.current = banner;
  const [gone, setGone] = useState(!present);
  useEffect(() => {
    if (present) {
      setGone(false);
      return;
    }
    const timer = window.setTimeout(() => setGone(true), FADE_OUT_MS);
    return () => window.clearTimeout(timer);
  }, [present]);
  const shown = banner ?? (gone ? null : last.current);
  if (!shown) return null;
  return (
    <div
      className={cn(
        "shrink-0 duration-fast",
        present ? "animate-in fade-in-0" : "animate-out fade-out-0 fill-mode-forwards",
      )}
    >
      {shown}
    </div>
  );
}

function useBrowserOffline(): boolean {
  const [offline, setOffline] = useState(() =>
    typeof navigator !== "undefined" ? navigator.onLine === false : false,
  );
  useEffect(() => {
    if (typeof window === "undefined") return;
    const onOffline = () => setOffline(true);
    const onOnline = () => setOffline(false);
    window.addEventListener("offline", onOffline);
    window.addEventListener("online", onOnline);
    return () => {
      window.removeEventListener("offline", onOffline);
      window.removeEventListener("online", onOnline);
    };
  }, []);
  return offline;
}

function useBannerContent(): ReactNode {
  const state = useConnectionStore((s) => s.state);
  const protocolMismatch = useConnectionStore((s) => s.protocolMismatch);
  const lastAnsweredAt = useConnectionStore((s) => s.daemonLastAnsweredAt);
  const daemonDown = useDaemonDown();
  const startMxr = useStartMxr();
  const browserOffline = useBrowserOffline();
  const [offlineSince, setOfflineSince] = useState<number | null>(null);
  const [now, setNow] = useState(() => Date.now());
  const disconnected = state === "offline" || state === "reconnecting";

  useEffect(() => {
    if (disconnected) {
      setOfflineSince((value) => value ?? Date.now());
      return;
    }
    setOfflineSince(null);
  }, [disconnected]);

  useEffect(() => {
    if (!disconnected) return;
    const handle = window.setInterval(() => setNow(Date.now()), 1_000);
    return () => window.clearInterval(handle);
  }, [disconnected]);

  if (protocolMismatch) {
    const actual = protocolMismatch.actualProtocol ?? "missing";
    return (
      <Banner kind="protocol" role="alert" icon={<AlertTriangle className="size-4" />}>
        mxr needs updating: this page and mxr are different versions (
        {protocolMismatch.requiredProtocol} and {actual}).{" "}
        {protocolMismatch.updateSteps.join(" · ")}.
      </Banner>
    );
  }

  const mailAge = lastAnsweredAt
    ? ` as of ${formatTime(new Date(lastAnsweredAt))}`
    : " loaded earlier";

  if (daemonDown && startMxr) {
    return (
      <Banner
        kind="daemon"
        role="status"
        icon={<WifiOff className="size-4" />}
        action={<StartMxrButton control={startMxr} />}
      >
        mxr isn&apos;t running. Showing mail{mailAge}.
        {startMxr.problem && ` ${startMxr.problem.text}`}
      </Banner>
    );
  }

  if (daemonDown || browserOffline) {
    const host = new URL(getBridgeBaseUrl()).hostname;
    if (browserOffline || !["localhost", "mxr.localhost", "127.0.0.1", "[::1]"].includes(host)) {
      return (
        <Banner kind="daemon" role="status" icon={<WifiOff className="size-4" />}>
          {browserOffline ? <>You&apos;re offline.</> : <>mxr isn&apos;t answering.</>} You can read
          saved mail. Changes work again when you reconnect.
        </Banner>
      );
    }
    return (
      <Banner
        kind="daemon"
        role="status"
        icon={<WifiOff className="size-4" />}
        action={
          <Button variant="outline" size="sm" onClick={() => copyCommand(START_COMMAND)}>
            Copy start command
          </Button>
        }
      >
        mxr isn&apos;t running. Showing mail{mailAge}. To start it, open the mxr app or run{" "}
        <code className="font-mono">{START_COMMAND}</code> in a terminal.
      </Banner>
    );
  }

  if (offlineSince && now - offlineSince >= STREAM_BANNER_DELAY_MS) {
    return (
      <Banner kind="stream" role="status" icon={<RefreshCw className="size-4" />}>
        mxr is reconnecting. You can still read your mail. New mail shows when it&apos;s back.
      </Banner>
    );
  }
  return null;
}
