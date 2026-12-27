import { useEffect, useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { AlertTriangle, Clock } from "lucide-react";
import { toast } from "sonner";

import { cancelScheduledSend, fetchScheduledSends, type ScheduledSend } from "./api";
import { PageSection } from "@/components/Page";
import { PageError, RuledList, RuledRow } from "@/components/PageParts";
import { Button } from "@/components/ui/button";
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

function recipients(send: ScheduledSend): string {
  const all = [...(send.to ?? []), ...(send.cc ?? []), ...(send.bcc ?? [])];
  if (all.length === 0) return "no recipients";
  return all.map((address) => address.name || address.email).join(", ");
}

const sendKey = (send: ScheduledSend) => `${send.draft_id}@${send.send_at}`;

function isMissingEndpoint(error: Error): boolean {
  return "status" in error && (error.status === 404 || error.status === 405);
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
  const cancel = useMutation({
    mutationFn: (send: ScheduledSend) => {
      stopSendHere(send.draft_id);
      return cancelScheduledSend(send.draft_id);
    },
    onSuccess: (_result, send) => {
      notLeaving(send.draft_id);
      tellOtherWindows({ stoppedDraftId: send.draft_id });
      toast.success(`Send cancelled. "${send.subject.trim() || "(no subject)"}" is in Drafts`);
      void qc.invalidateQueries({ queryKey: ["scheduled-sends"] });
      void qc.invalidateQueries({ queryKey: ["drafts"] });
    },
    onError: (error, send) => {
      wasStoppedHere(send.draft_id);
      toast.error("Couldn't cancel this message", { description: error.message });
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
        {rows.map((send) => (
          <RuledRow
            key={send.draft_id}
            title={send.subject.trim() || "(no subject)"}
            meta={
              <>
                <span className="inline-flex items-center gap-1">
                  <Clock className="size-3" aria-hidden="true" />
                  {formatDayTime(send.send_at)}
                  <span className="max-sm:hidden">({formatRelative(send.send_at)})</span>
                </span>
                {" · "}
                {recipients(send)}
                {send.last_attempt_outcome ? (
                  <span className="mt-0.5 flex items-center gap-1 text-warning">
                    <AlertTriangle className="size-3" aria-hidden="true" />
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
                onClick={() => {
                  const waiting = useWaitingSends
                    .getState()
                    .waiting.find((here) => here.draftId === send.draft_id);
                  if (!waiting) {
                    cancel.mutate(send);
                    return;
                  }
                  setStopped((keys) => new Set(keys).add(sendKey(send)));
                  waiting.onUndo();
                }}
              >
                Cancel send
              </Button>
            }
          />
        ))}
      </RuledList>
    </PageSection>
  );
}
