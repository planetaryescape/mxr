import { useEffect, useRef, useState, type RefObject } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { AlertTriangle, Clock, Paperclip } from "lucide-react";
import { toast } from "sonner";

import {
  cancelScheduledSend,
  fetchScheduledSendPreview,
  fetchScheduledSends,
  type ScheduledSend,
} from "./api";
import { PageSection } from "@/components/Page";
import { PageError, RuledList, RuledRow } from "@/components/PageParts";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { formatDayTime, formatRelative } from "@/lib/format";
import { useUiPrefs } from "@/state/uiPrefsStore";
import { hearOtherWindows, tellOtherWindows } from "@/state/sendNews";
import {
  notLeaving,
  stopSendHere,
  useWaitingSends,
  wasStoppedHere,
} from "@/state/waitingSendsStore";

const OUTCOME_TEXT: Record<string, string> = {
  sent: "The last attempt sent it",
  blocked: "Last attempt was blocked by a safety check",
  failed: "Last attempt failed",
  interrupted: "Last attempt was interrupted",
  uncertain: "It isn't certain that this was sent. Don't send it again",
};

function formatAddressList(
  addresses: ReadonlyArray<{ name?: string | null; email: string }> | undefined,
): string {
  if (!addresses || addresses.length === 0) return "";
  return addresses
    .map((address) => (address.name ? `${address.name} <${address.email}>` : address.email))
    .join(", ");
}

function recipients(send: ScheduledSend): string {
  const all = [...(send.to ?? []), ...(send.cc ?? []), ...(send.bcc ?? [])];
  if (all.length === 0) return "no recipients";
  return all.map((address) => address.name || address.email).join(", ");
}

const sendKey = (send: ScheduledSend) => `${send.draft_id}@${send.send_at}`;

function isMissingEndpoint(error: Error): boolean {
  return "status" in error && (error.status === 404 || error.status === 405);
}

function isAlreadyCancelled(error: Error): boolean {
  if ("code" in error && error.code === "send_not_scheduled") return true;
  if ("status" in error && error.status === 404) return true;
  return /not scheduled|already cancelled/i.test(error.message);
}

export function useScheduledSends() {
  const account = useUiPrefs((state) => state.accountScope);
  return useQuery({
    queryKey: ["scheduled-sends", account],
    queryFn: () => fetchScheduledSends(account),
    retry: (count, error) => !isMissingEndpoint(error) && count < 2,
  });
}

export function ScheduledSends() {
  const qc = useQueryClient();
  const sends = useScheduledSends();
  const [stopped, setStopped] = useState<ReadonlySet<string>>(new Set());
  const [viewing, setViewing] = useState<ScheduledSend | null>(null);
  const returnFocusRef = useRef<HTMLButtonElement | null>(null);
  const cancel = useMutation({
    mutationFn: (send: ScheduledSend) => {
      stopSendHere(send.draft_id);
      return cancelScheduledSend(send.draft_id);
    },
    onSuccess: (_result, send) => {
      notLeaving(send.draft_id);
      tellOtherWindows({ stoppedDraftId: send.draft_id });
      setViewing((current) => (current?.draft_id === send.draft_id ? null : current));
      toast.success(`Send cancelled. "${send.subject.trim() || "(no subject)"}" is in Drafts`);
      void qc.invalidateQueries({ queryKey: ["scheduled-sends"] });
      void qc.invalidateQueries({ queryKey: ["drafts"] });
    },
    onError: (error, send) => {
      wasStoppedHere(send.draft_id);
      if (isAlreadyCancelled(error)) {
        notLeaving(send.draft_id);
        setViewing((current) => (current?.draft_id === send.draft_id ? null : current));
        qc.setQueriesData<ScheduledSend[]>({ queryKey: ["scheduled-sends"] }, (old) =>
          old?.filter((row) => row.draft_id !== send.draft_id),
        );
        toast.info(`"${send.subject.trim() || "(no subject)"}" was already cancelled.`);
      } else {
        toast.error("Couldn't cancel this message", { description: error.message });
      }
      void qc.invalidateQueries({ queryKey: ["scheduled-sends"] });
      void qc.invalidateQueries({ queryKey: ["drafts"] });
    },
  });

  useEffect(
    () =>
      hearOtherWindows(() => {
        void qc.invalidateQueries({ queryKey: ["scheduled-sends"] });
        void qc.invalidateQueries({ queryKey: ["drafts"] });
      }),
    [qc],
  );

  function cancelSend(send: ScheduledSend) {
    const waiting = useWaitingSends
      .getState()
      .waiting.find((here) => here.draftId === send.draft_id);
    if (!waiting) {
      cancel.mutate(send);
      return;
    }
    setStopped((keys) => new Set(keys).add(sendKey(send)));
    setViewing((current) => (current?.draft_id === send.draft_id ? null : current));
    waiting.onUndo();
  }

  if (sends.isError && !isMissingEndpoint(sends.error))
    return (
      <PageSection title="Scheduled">
        <PageError
          title="Couldn't load your scheduled messages"
          error={sends.error}
          onRetry={() => void sends.refetch()}
        />
      </PageSection>
    );
  const rows = sends.data ?? [];
  if (rows.length === 0) return null;

  return (
    <PageSection title="Scheduled" description="These are sent at the time shown.">
      <RuledList label="Scheduled messages">
        {rows.map((send) => {
          const subject = send.subject.trim() || "(no subject)";
          return (
            <RuledRow
              key={send.draft_id}
              wrap
              title={subject}
              onOpen={(trigger) => {
                returnFocusRef.current = trigger;
                setViewing(send);
              }}
              openLabel={`Read scheduled message: ${subject}`}
              meta={
                <>
                  <span className="inline-flex items-center gap-1">
                    <Clock className="size-3 shrink-0" aria-hidden="true" />
                    {formatDayTime(send.send_at)}
                    <span className="max-sm:hidden">({formatRelative(send.send_at)})</span>
                  </span>
                  {" · "}
                  <span className="wrap-anywhere">{recipients(send)}</span>
                  {send.last_attempt_outcome ? (
                    <span className="mt-0.5 flex items-center gap-1 text-warning">
                      <AlertTriangle className="size-3 shrink-0" aria-hidden="true" />
                      {OUTCOME_TEXT[send.last_attempt_outcome] ??
                        `Last attempt: ${send.last_attempt_outcome.replaceAll("_", " ")}`}
                      {send.last_attempt_at ? ` ${formatRelative(send.last_attempt_at)}` : ""}
                    </span>
                  ) : null}
                </>
              }
              actions={
                <Button
                  variant="outline"
                  size="sm"
                  disabled={cancel.isPending || stopped.has(sendKey(send))}
                  onClick={() => cancelSend(send)}
                >
                  Cancel send
                </Button>
              }
            />
          );
        })}
      </RuledList>
      <ScheduledSendPreviewDialog
        send={viewing}
        cancelling={viewing ? cancel.isPending || stopped.has(sendKey(viewing)) : false}
        returnFocusRef={returnFocusRef}
        onClose={() => setViewing(null)}
        onCancelSend={() => {
          if (viewing) cancelSend(viewing);
        }}
      />
    </PageSection>
  );
}

function ScheduledSendPreviewDialog({
  send,
  cancelling,
  returnFocusRef,
  onClose,
  onCancelSend,
}: {
  send: ScheduledSend | null;
  cancelling: boolean;
  returnFocusRef: RefObject<HTMLButtonElement | null>;
  onClose: () => void;
  onCancelSend: () => void;
}) {
  const lastSendRef = useRef<ScheduledSend | null>(null);
  if (send) lastSendRef.current = send;
  const shown = send ?? lastSendRef.current;
  const subject = shown ? shown.subject.trim() || "(no subject)" : "";
  const preview = useQuery({
    queryKey: ["scheduled-send-preview", shown?.draft_id ?? ""],
    queryFn: () => fetchScheduledSendPreview(shown!.draft_id),
    enabled: Boolean(send),
    retry: false,
  });
  const toText = shown ? formatAddressList(shown.to) : "";
  const ccText = shown ? formatAddressList(shown.cc) : "";
  const bccText = shown ? formatAddressList(shown.bcc) : "";
  const body = preview.data?.body.trim() ?? "";

  return (
    <Dialog open={Boolean(send)} onOpenChange={(open) => !open && onClose()}>
      {shown ? (
        <DialogContent
          className="max-w-xl"
          onCloseAutoFocus={(event) => {
            const trigger = returnFocusRef.current;
            returnFocusRef.current = null;
            if (trigger?.isConnected) {
              event.preventDefault();
              trigger.focus({ preventScroll: true });
            }
          }}
        >
          <DialogHeader>
            <DialogTitle className="wrap-anywhere pr-8">{subject}</DialogTitle>
            <DialogDescription>
              Scheduled for {formatDayTime(shown.send_at)} ({formatRelative(shown.send_at)}).
              {shown.last_attempt_outcome
                ? ` ${
                    OUTCOME_TEXT[shown.last_attempt_outcome] ??
                    `Last attempt: ${shown.last_attempt_outcome.replaceAll("_", " ")}`
                  }.`
                : ""}
            </DialogDescription>
          </DialogHeader>
          <dl className="space-y-1.5 border-y border-rule-soft py-3 text-xs">
            {preview.data?.from ? (
              <div className="flex gap-2">
                <dt className="w-12 shrink-0 text-text-3">From</dt>
                <dd className="min-w-0 wrap-anywhere text-text-1">{preview.data.from}</dd>
              </div>
            ) : null}
            <div className="flex gap-2">
              <dt className="w-12 shrink-0 text-text-3">To</dt>
              <dd className="min-w-0 wrap-anywhere text-text-1">{toText || "No recipients"}</dd>
            </div>
            {ccText ? (
              <div className="flex gap-2">
                <dt className="w-12 shrink-0 text-text-3">Cc</dt>
                <dd className="min-w-0 wrap-anywhere text-text-1">{ccText}</dd>
              </div>
            ) : null}
            {bccText ? (
              <div className="flex gap-2">
                <dt className="w-12 shrink-0 text-text-3">Bcc</dt>
                <dd className="min-w-0 wrap-anywhere text-text-1">{bccText}</dd>
              </div>
            ) : null}
          </dl>
          <div className="max-h-72 overflow-y-auto text-sm leading-relaxed text-text-1">
            {preview.isPending ? (
              <p role="status" className="type-meta text-text-2">
                Loading message…
              </p>
            ) : preview.isError ? (
              <div role="alert" className="space-y-2">
                <p className="type-meta text-danger">
                  Could not load the message text. {preview.error.message}
                </p>
                <Button variant="outline" size="sm" onClick={() => void preview.refetch()}>
                  Try again
                </Button>
              </div>
            ) : body ? (
              <div className="whitespace-pre-wrap wrap-anywhere">{body}</div>
            ) : (
              <p className="type-meta text-text-3">(no message text)</p>
            )}
          </div>
          {preview.data && preview.data.attachments.length > 0 ? (
            <div className="flex flex-wrap gap-1.5 border-t border-rule-soft pt-3 text-xs text-text-2">
              {preview.data.attachments.map((file) => (
                <span
                  key={file}
                  className="inline-flex items-center gap-1 rounded-md border border-border px-2 py-0.5"
                >
                  <Paperclip className="size-3 shrink-0" aria-hidden="true" />
                  <span className="wrap-anywhere">{file}</span>
                </span>
              ))}
            </div>
          ) : null}
          <DialogFooter>
            <Button variant="outline" size="sm" disabled={cancelling} onClick={onCancelSend}>
              Cancel send
            </Button>
            <Button variant="secondary" size="sm" onClick={onClose}>
              Close
            </Button>
          </DialogFooter>
        </DialogContent>
      ) : null}
    </Dialog>
  );
}
