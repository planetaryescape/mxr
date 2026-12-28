import { Link } from "@tanstack/react-router";
import { AlertTriangle } from "lucide-react";
import { useState, type ReactNode } from "react";

import { useSignInAgain } from "./AccountSyncHealth";
import { useFreshnessQuery } from "./api";
import {
  ago,
  effectiveHealth,
  healthTone,
  isCalm,
  latestMail,
  senderName,
  syncLine,
  wentTo,
  worstAccount,
  needsSignIn,
  type AccountFreshness,
  type Arrival,
  type Freshness,
  type SyncHealth,
} from "./copy";
import { Button } from "@/components/ui/button";
import { syncNow } from "@/features/mailbox/actions";
import { Popover, PopoverContent, PopoverTrigger } from "@/components/ui/popover";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { formatLongDate, formatTime, formatWhen, startOfDay } from "@/lib/format";
import { useClockLabel } from "@/lib/minuteClock";
import { cn } from "@/lib/utils";
import { reasonText } from "@/components/ReasonLine";
import { StatusDot } from "@/components/StatusDot";

const DOT_TONE = {
  ok: "bg-success",
  warn: "bg-warning",
  bad: "bg-destructive",
} as const;

interface SyncState {
  health: SyncHealth;
  line: string;
  account?: AccountFreshness;
}

function useSyncState(data: Freshness | undefined): SyncState {
  useClockLabel((now) => {
    const worst = data ? worstAccount(data, now) : undefined;
    return worst && data
      ? `${worst.account_id} ${syncLine(worst, data.stale_after_secs, now)}`
      : "";
  });
  const now = new Date();
  const account = data ? worstAccount(data, now) : undefined;
  if (!account || !data) return { health: "ok", line: "" };
  return {
    account,
    health: effectiveHealth(account, data.stale_after_secs, now),
    line: syncLine(account, data.stale_after_secs, now),
  };
}

function syncDetailsLink(sync: SyncState) {
  return sync.account
    ? ({ to: "/accounts/$key", params: { key: sync.account.account_id } } as const)
    : ({ to: "/diagnostics" } as const);
}

function absolute(value: string): string {
  const date = new Date(value);
  return startOfDay(date) === startOfDay(new Date()) ? formatTime(date) : formatLongDate(date);
}

export function FreshnessIndicator({
  compact = false,
  reason,
  note,
  leading,
}: {
  compact?: boolean;
  reason?: string | null;
  note?: string | null;
  leading?: ReactNode;
}) {
  const { data } = useFreshnessQuery();
  const [open, setOpen] = useState(false);
  const newest = data?.newest_message_at ?? null;
  const short = Boolean(reason) && !compact;
  const latest = useClockLabel((now) =>
    compact || short
      ? newest
        ? ago(newest, now)
        : compact
          ? "no mail"
          : "no mail yet"
      : latestMail(newest, now),
  );
  const sync = useSyncState(data);
  if (!data) return null;
  const calm = isCalm(sync.health);

  const trigger = (
    <PopoverTrigger asChild>
      <button
        type="button"
        className={cn(
          "inline-flex shrink-0 items-center gap-1.5 rounded-sm px-1 hover:bg-muted hover:text-foreground",
          compact && "h-8 text-xs tabular-nums text-muted-foreground",
        )}
        data-testid="freshness-trigger"
      >
        {calm ? null : (
          <StatusDot
            data-tone={healthTone(sync.health)}
            className={cn("size-1.5", DOT_TONE[healthTone(sync.health)])}
          />
        )}
        <span>{latest}</span>
        {compact ? (
          <span className="sr-only">
            , {latestMail(newest, new Date())}, {calm ? sync.line : `warning: ${sync.line}`}. Show
            the last arrivals
          </span>
        ) : null}
      </button>
    </PopoverTrigger>
  );

  return (
    <span
      className={cn(
        "inline-flex max-w-[60vw] items-center gap-1.5",
        compact ? "min-w-0 shrink-0" : "min-w-[9rem] shrink-[1000]",
      )}
      data-testid="freshness"
    >
      <Popover open={open} onOpenChange={setOpen}>
        {newest ? (
          <Tooltip>
            <TooltipTrigger asChild>{trigger}</TooltipTrigger>
            <TooltipContent>{absolute(newest)}</TooltipContent>
          </Tooltip>
        ) : (
          trigger
        )}
        <PopoverContent
          align={compact ? "end" : "start"}
          side={compact ? "bottom" : "top"}
          data-passive-popover=""
          onOpenAutoFocus={(event) => {
            if (document.querySelector("[data-compose-surface]")) event.preventDefault();
          }}
          className="w-[min(22rem,calc(100vw-2rem))] p-0"
          aria-label="Last arrivals"
        >
          <ArrivalsPanel data={data} sync={sync} onNavigate={() => setOpen(false)} />
        </PopoverContent>
      </Popover>
      {compact ? null : (
        <>
          {calm && reason ? (
            <span
              data-testid="status-reason"
              title={reasonText(reason) + (note ? ` · ${note}` : "")}
              className="min-w-0 truncate text-text-2"
            >
              {leading}
              {reasonText(reason)}
              {note ? ` · ${note}` : ""}
            </span>
          ) : calm ? null : (
            <Link
              {...syncDetailsLink(sync)}
              className="inline-flex min-w-0 items-center gap-1 rounded-sm px-1 text-warning hover:bg-muted"
              title="Sync details"
              data-testid="freshness-warning"
            >
              <AlertTriangle aria-hidden className="size-3 shrink-0" />
              <span className="truncate">{sync.line}</span>
            </Link>
          )}
        </>
      )}
    </span>
  );
}

function ArrivalsPanel({
  data,
  sync,
  onNavigate,
}: {
  data: Freshness;
  sync: SyncState;
  onNavigate: () => void;
}) {
  const calm = isCalm(sync.health);
  const signInAgain = useSignInAgain();
  return (
    <div className="font-sans text-xs">
      <p className="border-b border-border px-3 py-2 text-2xs font-medium text-muted-foreground">
        Last arrivals
      </p>
      {data.arrivals.length === 0 ? (
        <p className="px-3 py-3 text-muted-foreground">No mail yet.</p>
      ) : (
        <ul className="py-1">
          {data.arrivals.map((arrival) => (
            <li key={arrival.message_id}>
              <ArrivalRow arrival={arrival} onOpen={onNavigate} />
            </li>
          ))}
        </ul>
      )}
      <div className="space-y-1 border-t border-border px-3 py-2 text-2xs text-muted-foreground">
        {data.accounts.length > 1 ? (
          <ul className="space-y-0.5">
            {data.accounts.map((account) => (
              <AccountLine
                key={account.account_id}
                account={account}
                staleAfterSecs={data.stale_after_secs}
              />
            ))}
          </ul>
        ) : null}
        <p className="flex items-center justify-between gap-3">
          <span className={cn("min-w-0", !calm && "text-warning")}>
            {calm ? `Sync: ${sync.line}` : sync.line}
          </span>
          {sync.account && needsSignIn(sync.account) ? (
            <button
              type="button"
              onClick={() => {
                onNavigate();
                if (sync.account) signInAgain(sync.account.account_id);
              }}
              className="shrink-0 font-medium text-foreground underline-offset-2 hover:underline"
            >
              Sign in again
            </button>
          ) : (
            <Link
              {...syncDetailsLink(sync)}
              onClick={onNavigate}
              className="shrink-0 underline-offset-2 hover:text-foreground hover:underline"
            >
              Details
            </Link>
          )}
        </p>
        <Button
          variant="secondary"
          size="sm"
          className="mt-2 w-full"
          onClick={() => {
            onNavigate();
            void syncNow();
          }}
        >
          Check for new mail
        </Button>
      </div>
    </div>
  );
}

function AccountLine({
  account,
  staleAfterSecs,
}: {
  account: AccountFreshness;
  staleAfterSecs: number;
}) {
  const line = useClockLabel(
    (now) =>
      `${account.account_name}: ${latestMail(account.newest_message_at, now)}, ${syncLine(account, staleAfterSecs, now)}`,
  );
  return <li>{line}</li>;
}

function ArrivalRow({ arrival, onOpen }: { arrival: Arrival; onOpen: () => void }) {
  const received = new Date(arrival.received_at);
  const when =
    startOfDay(received) === startOfDay(new Date()) ? formatTime(received) : formatWhen(received);
  return (
    <Link
      to="/m/$mailbox/$threadId"
      params={{ mailbox: "inbox", threadId: arrival.thread_id }}
      search={{ message: arrival.message_id }}
      onClick={onOpen}
      className="grid grid-cols-[4.5rem_minmax(0,1fr)] gap-x-2 px-3 py-1.5 hover:bg-muted focus-visible:bg-muted"
      data-testid="freshness-arrival"
    >
      <time dateTime={arrival.received_at} className="text-xs tabular-nums text-muted-foreground">
        {when}
      </time>
      <span className="truncate text-foreground">{senderName(arrival)}</span>
      <span className="col-start-2 truncate text-2xs text-muted-foreground">
        {wentTo(arrival)}
        {arrival.subject ? ` · ${arrival.subject}` : ""}
      </span>
    </Link>
  );
}
