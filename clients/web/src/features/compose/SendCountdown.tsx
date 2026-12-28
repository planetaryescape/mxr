import { useEffect, useState } from "react";
import { toast } from "sonner";

import { UndoLabel } from "@/components/ui/sonner";
import { undoStopsSend, useUndo } from "@/state/undoStore";
import { useWaitingSends, type SendOutcome, type WaitingSend } from "@/state/waitingSendsStore";

const OUTCOME_WORDS = {
  sent: "Sent",
  stopped: "Stopped. In Drafts",
} satisfies Record<SendOutcome, string>;

const STILL_SENDING = "This message is still sending. Undo the send to change it.";
const CLICK_THROUGH_MS = 400;
const CLICK_THROUGH_PX = 24;

let lastId = 0;

function suppressClickThrough(event?: { clientX?: number; clientY?: number }): void {
  if (typeof window === "undefined" || !event) return;
  const { clientX, clientY } = event;
  if (typeof clientX !== "number" || typeof clientY !== "number") return;
  if (clientX === 0 && clientY === 0) return;
  const until = Date.now() + CLICK_THROUGH_MS;
  const stop = (next: Event) => {
    if (Date.now() > until) {
      cleanup();
      return;
    }
    if (!(next instanceof MouseEvent)) return;
    if (
      next.target instanceof Element &&
      next.target.closest("[data-sonner-toaster], [data-compose-surface]")
    )
      return;
    if (
      Math.abs(next.clientX - clientX) <= CLICK_THROUGH_PX &&
      Math.abs(next.clientY - clientY) <= CLICK_THROUGH_PX
    ) {
      next.preventDefault();
      next.stopImmediatePropagation();
    }
  };
  const events = ["pointerdown", "mousedown", "mouseup", "click", "dblclick"] as const;
  const cleanup = () => {
    window.clearTimeout(timer);
    for (const type of events) window.removeEventListener(type, stop, true);
  };
  for (const type of events) window.addEventListener(type, stop, true);
  const timer = window.setTimeout(cleanup, CLICK_THROUGH_MS);
}

function useSecondsLeft(deadline: number): number {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const timer = window.setInterval(() => setNow(Date.now()), 250);
    return () => window.clearInterval(timer);
  }, []);
  return Math.max(0, Math.ceil((deadline - now) / 1000));
}

export function SendCountdownTitle({ deadline }: { deadline: number }) {
  const seconds = useSecondsLeft(deadline);
  return (
    <span data-testid="send-countdown" className="tabular-nums">
      {seconds > 0 ? `Sending in ${seconds}s` : "Sending…"}
    </span>
  );
}

function SendCountdownBar({ seconds }: { seconds: number }) {
  return (
    <span aria-hidden className="mt-2 block h-0.5 w-full overflow-hidden bg-muted">
      <span
        data-testid="send-countdown-bar"
        className="countdown-drain block h-full w-full bg-primary"
        style={{ "--countdown-duration": `${seconds}s` } as React.CSSProperties}
      />
    </span>
  );
}

function SendUndoLabel({ onUndo }: { onUndo: () => void }) {
  const takesU = useUndo((s) => undoStopsSend(s, onUndo));
  return takesU ? <UndoLabel /> : "Undo";
}

function WaitingRow({ send }: { send: WaitingSend }) {
  const askedFor = useWaitingSends((s) => s.askedFor === send.draftId);
  return (
    <li className="flex items-center gap-2">
      <span className="min-w-0 flex-1">
        <span className="block truncate">{send.label ?? send.summary}</span>
        <SendCountdownTitle deadline={send.deadline} />
        {askedFor && <span className="block">{STILL_SENDING}</span>}
      </span>
      <button
        type="button"
        data-button
        aria-label={`Undo send. ${send.label ?? send.summary}`}
        onClick={(event) => {
          suppressClickThrough(event);
          send.onUndo();
        }}
      >
        <SendUndoLabel onUndo={send.onUndo} />
      </button>
    </li>
  );
}

function SendsList() {
  const { waiting, settled } = useWaitingSends();
  return (
    <ul data-testid="waiting-sends" className="mt-1 grid grid-cols-[minmax(0,1fr)] gap-2">
      {waiting.toReversed().map((send) => (
        <WaitingRow key={send.id} send={send} />
      ))}
      {settled.map((send) => (
        <li key={send.id}>
          <span className="block truncate">{send.label ?? send.summary}</span>
          {OUTCOME_WORDS[send.outcome]}
        </li>
      ))}
    </ul>
  );
}

function present(toastId: string): void {
  const { waiting, settled, askedFor } = useWaitingSends.getState();
  const options = {
    id: toastId,
    duration: Infinity,
    onDismiss: () => {
      if (useWaitingSends.getState().toastId === toastId)
        useWaitingSends.setState({ toastId: null });
    },
  };
  const [only] = waiting;
  if (only && waiting.length === 1 && settled.length === 0) {
    toast(<SendCountdownTitle deadline={only.deadline} />, {
      ...options,
      description: (
        <>
          <span className="block">{only.summary}</span>
          {askedFor === only.draftId && <span className="block">{STILL_SENDING}</span>}
          <SendCountdownBar seconds={only.seconds} />
        </>
      ),
      action: {
        label: <SendUndoLabel onUndo={only.onUndo} />,
        onClick: (event) => {
          suppressClickThrough(event);
          only.onUndo();
        },
      },
    });
    return;
  }
  toast(waiting.length === 1 ? "1 email waiting" : `${waiting.length} emails waiting`, {
    ...options,
    description: <SendsList />,
    action: undefined,
  });
}

export function showStillSending(draftId: string): boolean {
  const { toastId: before, waiting } = useWaitingSends.getState();
  const asked = waiting.find((send) => send.draftId === draftId);
  if (!asked) return false;
  const toastId = `waiting-sends-${++lastId}`;
  useWaitingSends.setState({ toastId, askedFor: draftId });
  if (before) toast.dismiss(before);
  asked.onAskedFor();
  present(toastId);
  return true;
}

function refresh(): void {
  const { toastId, waiting } = useWaitingSends.getState();
  if (waiting.length === 0) {
    useWaitingSends.setState({ toastId: null, settled: [], askedFor: null });
    if (toastId) toast.dismiss(toastId);
  } else if (toastId) present(toastId);
}

export interface SendCountdown {
  close: () => void;
  tellBesideOthers: (outcome: SendOutcome) => boolean;
}

export function showSendCountdown({
  seconds,
  summary,
  label,
  draftId,
  replyToMessageId,
  deadline = Date.now() + seconds * 1000,
  onUndo,
  onAskedFor,
}: {
  seconds: number;
  summary: string;
  label?: string;
  draftId: string;
  replyToMessageId?: string;
  deadline?: number;
  onUndo: () => void;
  onAskedFor: () => void;
}): SendCountdown {
  const id = ++lastId;
  const before = useWaitingSends.getState();
  const toastId = `waiting-sends-${id}`;
  if (before.toastId) toast.dismiss(before.toastId);
  const send = {
    id,
    summary,
    label,
    draftId,
    replyToMessageId,
    seconds,
    deadline,
    onUndo,
    onAskedFor,
  };
  useWaitingSends.setState({
    toastId,
    waiting: [...before.waiting, send].toSorted((a, b) => a.deadline - b.deadline),
    askedFor: null,
  });
  present(toastId);
  return {
    close: () => {
      const { waiting } = useWaitingSends.getState();
      if (!waiting.some((other) => other.id === id)) return;
      useWaitingSends.setState({ waiting: waiting.filter((other) => other.id !== id) });
      refresh();
    },
    tellBesideOthers: (outcome) => {
      const { toastId: shown, waiting, settled } = useWaitingSends.getState();
      if (!shown || waiting.length === 0) return false;
      useWaitingSends.setState({ settled: [...settled, { id, summary, label, outcome }] });
      refresh();
      return true;
    },
  };
}
