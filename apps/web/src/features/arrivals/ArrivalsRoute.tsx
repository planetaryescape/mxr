import { Link, useNavigate } from "@tanstack/react-router";
import { useEffect, useRef, useState } from "react";

import { ActionKey } from "@/components/ActionKey";
import { ModeFrame } from "@/components/ModeFrame";
import { PageFrame } from "@/components/PageFrame";
import { Row, RowVerb, type LampVia } from "@/components/Row";
import { PageError, PageSkeleton } from "@/components/PageParts";
import { useDelayedPending } from "@/hooks/useDelayedPending";
import { useShortcutScope } from "@/hooks/useShortcutScope";
import { definedShortcut } from "@/lib/actions/definition";
import { formatTime } from "@/lib/format";
import { useScopeController } from "@/lib/keys/controllers";
import { useLitReason } from "@/state/litReasonStore";

import { useArrivalList } from "./api";
import { listTitle } from "./arrivalLine";
import { openMovePicker } from "./moves";
import { moveCommands } from "./moveSubjects";
import { isMode, type ArrivalBucket, type ArrivalItem } from "./types";
import { useKeymapVersion } from "@/state/keymapStore";

export function ArrivalsRoute({
  bucket,
  since,
  until,
}: {
  bucket?: ArrivalBucket;
  since?: string;
  until?: string;
}) {
  const list = useArrivalList({ bucket, since, until });
  const phase = useDelayedPending(list.isLoading);
  return (
    <section
      aria-labelledby="arrivals-title"
      className="flex min-h-0 flex-1 flex-col bg-background"
    >
      <PageFrame
        titleId="arrivals-title"
        eyebrow={
          <Link to="/now" className="hover:text-text-1 hover:underline">
            Back to Now
          </Link>
        }
        title={list.data ? listTitle(list.data.total, bucket, list.data.since) : "Arrivals"}
        purpose={
          <>
            Newest first. <ActionKey id="modes.move" /> moves an email,{" "}
            <ActionKey id="modes.move-sender" /> everything from its sender.
          </>
        }
      />
      {phase !== "ready" ? (
        <PageSkeleton framed lead="avatar" shown={phase === "skeleton"} />
      ) : list.isError ? (
        <PageError
          framed
          title="Couldn't load these emails"
          error={list.error}
          onRetry={() => void list.refetch()}
        />
      ) : list.data && list.data.items.length > 0 ? (
        <ArrivalRows items={list.data.items} total={list.data.total} />
      ) : (
        <p className="px-5 py-6 text-sm text-muted-foreground">None arrived here in this window.</p>
      )}
    </section>
  );
}

function ArrivalRows({ items, total }: { items: ArrivalItem[]; total: number }) {
  useKeymapVersion();
  const navigate = useNavigate();
  const [cursor, setCursor] = useState(0);
  const [via, setVia] = useState<LampVia>("key");
  const listRef = useRef<HTMLUListElement>(null);
  const at = Math.min(cursor, items.length - 1);
  const lit = items[at];
  const move = (delta: number) => {
    setVia("key");
    setCursor(Math.min(items.length - 1, Math.max(0, at + delta)));
  };
  useEffect(() => {
    listRef.current?.querySelector(`[data-index="${at}"]`)?.scrollIntoView({ block: "nearest" });
  }, [at]);

  useLitReason(lit ? `went to ${lit.chip.replace(/^→\s*/, "")}` : null, null, lit?.account_id);
  useShortcutScope("arrivals");
  useScopeController("arrivals", {
    down: () => move(1),
    up: () => move(-1),
    open: () => {
      if (lit) void navigate({ to: threadPath(lit) });
    },
    ...moveCommands(() => (lit ? subjectOf(lit) : null)),
  });

  return (
    <div className="min-h-0 flex-1 overflow-y-auto pb-6">
      <ModeFrame width="list">
        <ul ref={listRef} aria-label="Emails" className="grid grid-cols-[minmax(0,1fr)]">
          {items.map((item, index) => (
            <Row
              key={item.message_id}
              accountId={item.account_id}
              data-index={index}
              data-testid="arrival-row"
              aria-current={index === at ? "true" : undefined}
              lit={index === at}
              via={via}
              unread={item.unread}
              onPointerDownCapture={() => {
                setVia("pointer");
                setCursor(index);
              }}
              onFocusCapture={() => setCursor(index)}
              renderMain={(content, className) => (
                <Link to={threadPath(item)} className={className}>
                  {content}
                </Link>
              )}
              primary={item.sender_name || item.sender_email}
              secondary={item.subject || "(no subject)"}
              trail={item.chip}
              time={
                <time dateTime={item.first_seen_at}>
                  {formatTime(new Date(item.first_seen_at))}
                </time>
              }
              verbs={
                <RowVerb
                  keys={definedShortcut("modes.move")}
                  label="move"
                  ariaLabel={`Move "${item.subject || "(no subject)"}" to another mode`}
                  onClick={() => openMovePicker(subjectOf(item))}
                />
              }
            />
          ))}
        </ul>
        {total > items.length ? (
          <p className="type-meta px-5 pt-3 text-text-3">
            The newest {items.length} of {total}.
          </p>
        ) : null}
      </ModeFrame>
    </div>
  );
}

function threadPath(item: ArrivalItem): string {
  return `/m/archive/${encodeURIComponent(item.thread_id)}`;
}

function subjectOf(item: ArrivalItem) {
  return {
    messageId: item.message_id,
    label: item.subject || "(no subject)",
    senderLabel: item.sender_name || item.sender_email,
    here: isMode(item.bucket) ? item.bucket : undefined,
  };
}
