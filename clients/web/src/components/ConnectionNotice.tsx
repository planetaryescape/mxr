import { AlertTriangle, CloudOff } from "lucide-react";
import { useEffect, useState } from "react";

import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { useDaemonDown } from "@/lib/daemonAvailability";
import { formatTime } from "@/lib/format";
import { cn } from "@/lib/utils";
import { useConnectionStore } from "@/state/connectionStore";

const SETTLE_MS = 5_000;

function useSettled(value: boolean, delayMs: number): boolean {
  const [settled, setSettled] = useState(false);
  useEffect(() => {
    if (!value) {
      setSettled(false);
      return;
    }
    const timer = setTimeout(() => setSettled(true), delayMs);
    return () => clearTimeout(timer);
  }, [delayMs, value]);
  return value && settled;
}

export function ConnectionNotice() {
  const status = useConnectionStore((s) => s.state);
  const lastErrorAt = useConnectionStore((s) => s.lastErrorAt);
  const errorMessage = useConnectionStore((s) => s.errorMessage);
  const mismatch = useConnectionStore((s) => s.protocolMismatch);
  const daemonDown = useDaemonDown();
  const lastAnsweredAt = useConnectionStore((s) => s.daemonLastAnsweredAt);
  const waiting = useSettled(status !== "connected" && status !== "unauthorized", SETTLE_MS);
  const notice = daemonDown
    ? {
        label: lastAnsweredAt
          ? `Not running. Mail as of ${formatTime(new Date(lastAnsweredAt))}`
          : "Not running",
        detail:
          "Start mxr on the computer that holds your mail. Run mxr restart if it does not come back.",
        bad: false,
      }
    : mismatch
      ? {
          label: "Update needed",
          detail: "This page and mxr are different versions. Update mxr, then reload the page.",
          bad: true,
        }
      : status === "unauthorized"
        ? {
            label: "Sign in again",
            detail: "This browser is not allowed to open your mail. Open mxr from its own link.",
            bad: true,
          }
        : waiting
          ? {
              label: "No live updates",
              detail: "New mail shows when you reload. mxr is trying to connect again.",
              bad: false,
            }
          : null;
  if (!notice) return null;
  const Icon = notice.bad ? AlertTriangle : CloudOff;
  return (
    <Tooltip>
      <TooltipTrigger asChild>
        <button
          type="button"
          className={cn(
            "inline-flex min-h-6 shrink-0 items-center gap-1.5 rounded-sm px-1 outline-none focus-visible:ring-2 focus-visible:ring-ring",
            notice.bad ? "text-danger" : "text-warning",
          )}
        >
          <Icon aria-hidden className="size-3.5" />
          {notice.label}
        </button>
      </TooltipTrigger>
      <TooltipContent className="max-w-72">
        {notice.detail}
        {errorMessage ? <div className="mt-1 text-text-3">{errorMessage}</div> : null}
        {lastErrorAt ? (
          <div className="mt-1 text-text-3">Last try: {formatTime(new Date(lastErrorAt))}</div>
        ) : null}
      </TooltipContent>
    </Tooltip>
  );
}
