import type { LucideIcon } from "lucide-react";
import { Link } from "@tanstack/react-router";
import { useEffect, useState, type ReactNode } from "react";

import { MODE_GLYPHS, type ModeGlyphId } from "@/components/ModeMark";
import { ModeFrame } from "@/components/ModeFrame";
import { AvatarSkeleton } from "@/components/Avatar";
import { explainError, type ErrorFix } from "@/components/RequestError";
import { Row } from "@/components/Row";
import { Button } from "@/components/ui/button";
import { useStartMxr } from "@/features/desktop/startMxr";
import { StartMxrButton } from "@/features/desktop/StartMxrButton";
import { copyCommand, START_COMMAND, UPDATE_COMMAND } from "@/lib/copyCommand";
import { useDaemonDown } from "@/lib/daemonAvailability";
import { SoundOffer } from "@/features/sound/SoundOffer";
import { cn } from "@/lib/utils";

function StateColumn({
  framed,
  className,
  testId,
  children,
}: {
  framed: boolean;
  className?: string;
  testId?: string;
  children: ReactNode;
}) {
  return framed ? (
    <ModeFrame data-testid={testId} className={cn("px-5 pt-6", className)}>
      {children}
    </ModeFrame>
  ) : (
    <div data-testid={testId} className={className}>
      {children}
    </div>
  );
}

const SKELETON_DELAY_MS = 150;

function useAfterDelay(delayMs: number): boolean {
  const [elapsed, setElapsed] = useState(false);
  useEffect(() => {
    const timer = setTimeout(() => setElapsed(true), delayMs);
    return () => clearTimeout(timer);
  }, [delayMs]);
  return elapsed;
}

const BAR_WIDTHS = ["w-2/5", "w-1/3", "w-1/2", "w-2/5", "w-3/5", "w-1/3"];
const LINE_WIDTHS = ["w-3/4", "w-2/3", "w-4/5", "w-1/2", "w-3/4", "w-3/5"];

function Bar({ className, delay }: { className: string; delay: number }) {
  return (
    <span
      aria-hidden
      className={cn("block h-3 animate-pulse bg-muted", className)}
      style={{ animationDelay: `${delay}ms` }}
    />
  );
}

export function PageSkeleton({
  rows = 8,
  label = "Loading",
  lead = "none",
  shown,
  framed = false,
}: {
  rows?: number;
  label?: string;
  lead?: "avatar" | "none";
  shown?: boolean;
  framed?: boolean;
}) {
  const delayed = useAfterDelay(SKELETON_DELAY_MS);
  const visible = shown ?? delayed;
  return (
    <StateColumn framed={framed} className={cn("overflow-hidden", framed && "px-0 pt-0")}>
      <div
        role="status"
        aria-busy="true"
        aria-label={label}
        data-testid={visible ? "page-skeleton" : undefined}
      >
        {visible ? (
          <ul aria-hidden className={cn(!framed && "-mx-2")}>
            {Array.from({ length: rows }, (_, index) => (
              <Row
                key={index}
                lit={false}
                aria-hidden
                lead={lead === "avatar" ? <AvatarSkeleton /> : undefined}
                primary={
                  <Bar className={BAR_WIDTHS[index % BAR_WIDTHS.length]!} delay={index * 40} />
                }
                secondary={
                  <Bar
                    className={cn(LINE_WIDTHS[index % LINE_WIDTHS.length]!, "opacity-70")}
                    delay={index * 40}
                  />
                }
                trail={<Bar className="w-10 opacity-60" delay={index * 40} />}
              />
            ))}
          </ul>
        ) : null}
      </div>
    </StateColumn>
  );
}

export function GoToInbox() {
  return (
    <Button asChild variant="outline" size="sm">
      <Link to="/m/$mailbox" params={{ mailbox: "inbox" }}>
        Go to Inbox
      </Link>
    </Button>
  );
}

function ErrorAction({ fix, onRetry }: { fix: ErrorFix; onRetry?: () => void }) {
  const daemonDown = useDaemonDown();
  const startMxr = useStartMxr();
  switch (fix) {
    case "retry":
      return onRetry ? (
        <Button variant="outline" size="sm" onClick={onRetry}>
          Try again
        </Button>
      ) : null;
    case "inbox":
      return <GoToInbox />;
    case "start":
      if (daemonDown) return null;
      if (startMxr)
        return (
          <>
            <StartMxrButton control={startMxr} onStarted={onRetry} />
            {startMxr.problem ? (
              <span role="alert" className="type-body text-text-2">
                {startMxr.problem.text}
              </span>
            ) : null}
          </>
        );
      return (
        <Button variant="outline" size="sm" onClick={() => copyCommand(START_COMMAND)}>
          Copy start command
        </Button>
      );
    case "update":
      return (
        <Button variant="outline" size="sm" onClick={() => copyCommand(UPDATE_COMMAND)}>
          Copy update command
        </Button>
      );
    case "token":
      return (
        <Button asChild variant="outline" size="sm">
          <Link to="/settings/$section" params={{ section: "token" }}>
            Reconnect this browser
          </Link>
        </Button>
      );
    case "sign-in":
      return (
        <Button asChild variant="outline" size="sm">
          <a href="/api/v1/remote/browser-launch">Sign in again</a>
        </Button>
      );
    case "none":
      return null;
  }
}

export function PageError({
  title,
  error,
  onRetry,
  onBack,
  backLabel = "Back",
  subject,
  framed = false,
  as: Heading = "h2",
}: {
  title?: string;
  error: unknown;
  onRetry?: () => void;
  onBack?: () => void;
  backLabel?: string;
  subject?: string;
  framed?: boolean;
  as?: "h1" | "h2";
}) {
  const explanation = explainError(error, subject);
  const heading = explanation.generic && title ? title : explanation.heading;
  const fallbackNow = explanation.fix === "none" && !onBack;
  return (
    <StateColumn framed={framed} testId="page-error" className="flex flex-col items-start gap-1">
      <div role="alert" className="flex min-w-0 flex-col items-start gap-1">
        <Heading className="type-heading text-text-1">{heading}</Heading>
        <p className="type-body max-w-[65ch] text-text-2">{explanation.body}</p>
        <div className="mt-3 flex flex-wrap items-center gap-2 empty:hidden">
          <ErrorAction fix={explanation.fix} onRetry={onRetry} />
          {onBack ? (
            <Button variant="ghost" size="sm" onClick={onBack}>
              {backLabel}
            </Button>
          ) : null}
          {fallbackNow ? (
            <Button asChild variant="outline" size="sm">
              <Link to="/now">Go to Now</Link>
            </Button>
          ) : null}
        </div>
        <details className="mt-3 max-w-full">
          <summary className="type-meta w-fit cursor-pointer text-text-3 underline underline-offset-4">
            Details
          </summary>
          <pre className="type-meta mt-1 whitespace-pre-wrap break-words text-text-2">
            {explanation.technical}
          </pre>
        </details>
      </div>
    </StateColumn>
  );
}

export function PageEmpty({
  title,
  body,
  action,
  glyph,
  icon,
  moment,
  framed = false,
}: {
  title: string;
  body?: ReactNode;
  action?: ReactNode;
  glyph?: ModeGlyphId;
  icon?: LucideIcon;
  moment?: ReactNode;
  framed?: boolean;
}) {
  const Glyph = glyph ? MODE_GLYPHS[glyph] : icon;
  return (
    <StateColumn framed={framed} testId="page-empty" className="flex flex-col items-start gap-1">
      {moment ? <div className="mb-4 animate-in fade-in-0 duration-base">{moment}</div> : null}
      {Glyph ? <Glyph aria-hidden className="mb-2 size-6 text-text-3" /> : null}
      <h2 className="type-heading text-text-1">{title}</h2>
      {body ? <p className="type-body max-w-[65ch] text-text-2">{body}</p> : null}
      {action ? <div className="mt-3">{action}</div> : null}
      {moment ? <SoundOffer /> : null}
    </StateColumn>
  );
}

export function RuledList({
  children,
  label,
  className,
}: {
  children: ReactNode;
  label?: string;
  className?: string;
}) {
  return (
    <ul aria-label={label} className={cn(className)}>
      {children}
    </ul>
  );
}

export function RuledRow({
  title,
  meta,
  aside,
  actions,
  onOpen,
  openLabel,
  current,
  wrap = false,
  className,
  children,
}: {
  title: ReactNode;
  meta?: ReactNode;
  aside?: ReactNode;
  actions?: ReactNode;
  onOpen?: (trigger: HTMLButtonElement) => void;
  openLabel?: string;
  current?: boolean;
  wrap?: boolean;
  className?: string;
  children?: ReactNode;
}) {
  const text = (
    <>
      <div
        className={cn(
          "type-body text-text-1",
          wrap ? "truncate max-sm:whitespace-normal max-sm:wrap-anywhere" : "truncate",
        )}
      >
        {title}
      </div>
      {meta ? (
        <div
          className={cn(
            "type-meta text-text-2",
            wrap ? "truncate max-sm:whitespace-normal max-sm:wrap-anywhere" : "truncate",
          )}
        >
          {meta}
        </div>
      ) : null}
    </>
  );
  return (
    <li
      aria-current={current ? "true" : undefined}
      className={cn(
        "group relative flex items-center gap-3 px-3 py-2.5",
        wrap && "max-sm:flex-wrap",
        current ? "bg-ink-lamp" : "hover:bg-ink-lamp/50",
        className,
      )}
    >
      {onOpen ? (
        <button
          type="button"
          onClick={(event) => onOpen(event.currentTarget)}
          className="min-w-0 flex-1 rounded-sm text-left outline-none focus-visible:ring-2 focus-visible:ring-ring"
        >
          {openLabel ? <span className="sr-only">{openLabel} </span> : null}
          {text}
        </button>
      ) : (
        <div className="min-w-0 flex-1">{text}</div>
      )}
      {children}
      {aside ? <div className="type-meta shrink-0 text-text-3">{aside}</div> : null}
      {actions ? <div className="flex shrink-0 items-center gap-1.5">{actions}</div> : null}
    </li>
  );
}

export function FactList({
  facts,
  columns = 2,
}: {
  facts: Array<[string, ReactNode]>;
  columns?: 1 | 2;
}) {
  return (
    <dl className={cn("grid gap-x-8", columns === 2 && "sm:grid-cols-2")}>
      {facts.map(([label, value]) => (
        <div
          key={label}
          className="flex items-baseline justify-between gap-4 border-b border-rule-soft py-1.5"
        >
          <dt className="type-meta shrink-0 text-text-2">{label}</dt>
          <dd className="type-meta min-w-0 break-words text-right text-text-1">{value}</dd>
        </div>
      ))}
    </dl>
  );
}

export function PageNote({ children, className }: { children: ReactNode; className?: string }) {
  return <p className={cn("mb-3 type-meta max-w-[65ch] text-text-2", className)}>{children}</p>;
}
