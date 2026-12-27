import { selectedWorkspace } from "@/lib/workspaceOwner";
import { queryOptions, useQueries, useQuery, type UseQueryResult } from "@tanstack/react-query";
import { useState } from "react";
import { Details } from "@/components/Details";
import { PageSection } from "@/components/Page";
import { Button } from "@/components/ui/button";
import { formatDayTime } from "@/lib/format";
import { fetchOrphanedDrafts } from "./api";
import {
  fetchSendOutcome,
  readSendReferences,
  recoverSendOutcome,
  type SendReference,
} from "./sendOutcomes";

export const orphanedDraftsQueryKey = ["drafts", "orphaned"] as const;

function outcomeQuery(reference: SendReference) {
  return queryOptions({
    queryKey: ["send-outcome", reference.binding, reference.accountId, reference.operationId],
    queryFn: () => fetchSendOutcome(reference.accountId, reference.operationId, reference.binding),
    refetchInterval: (query) =>
      ["waiting", "unknown"].includes(query.state.data?.outcome?.state ?? "") ? 30_000 : false,
  });
}

function OutcomeRow({
  reference,
  outcome,
  subject,
}: {
  reference: SendReference;
  outcome: UseQueryResult<Awaited<ReturnType<typeof fetchSendOutcome>>>;
  subject: string;
}) {
  const [preview, setPreview] = useState<{ evidence?: string; reason: string } | null>(null);
  const [recovering, setRecovering] = useState(false);
  const [recoveryError, setRecoveryError] = useState<string | null>(null);
  const state = outcome.data?.outcome?.state;
  async function recover(evidence?: string) {
    setRecovering(true);
    setRecoveryError(null);
    try {
      const operationId = outcome.data?.outcome?.identity.operation_id ?? reference.operationId;
      const result = await recoverSendOutcome({ ...reference, operationId }, evidence);
      if (evidence) {
        setPreview(null);
        await outcome.refetch();
      } else
        setPreview(
          result.kind === "SendRecoveryPreview"
            ? {
                evidence: result.recoverable ? (result.evidence_sha256 ?? undefined) : undefined,
                reason: result.reason,
              }
            : { reason: "no evidence" },
        );
    } catch (error) {
      setRecoveryError(error instanceof Error ? error.message : "Couldn't check this message.");
    } finally {
      setRecovering(false);
    }
  }
  const found = outcome.data?.outcome;
  const retryAt = found?.recovery?.retry_at;
  const description = outcome.isError
    ? "Couldn't check if this was sent. Check again before you send it again."
    : state === "waiting"
      ? `Waiting to send. It tries again on its own${retryAt ? ` on ${formatDayTime(retryAt)}` : ""}. Don't send it again.`
      : state === "not_accepted"
        ? "Not sent. Look at the draft before you send it again."
        : state === "unknown"
          ? "It isn't certain that this was sent. Don't send it again yet."
          : "Not sent. The draft is still saved.";
  return (
    <li className="flex flex-wrap items-start gap-x-3 gap-y-2 border-b border-rule-soft py-3">
      <div className="min-w-0 flex-1 basis-64">
        <p className="type-body truncate text-text-1">{subject}</p>
        <p className="type-meta text-text-2">{description}</p>
        {state === "not_accepted" && found?.recovery?.reason ? (
          <p className="type-meta text-text-2">
            Reason: {found.recovery.reason.replaceAll("_", " ")}.
          </p>
        ) : null}
        {recoveryError ? (
          <p role="alert" className="type-meta text-danger">
            {recoveryError}
          </p>
        ) : null}
        {preview ? (
          <p role="status" className="type-meta text-text-2">
            {preview.evidence
              ? "This was not sent. It is safe to finish sending it."
              : "It still isn't certain. Look in your Sent folder before you send it again."}
          </p>
        ) : null}
        <Details className="mt-1">
          <div className="type-meta space-y-1 break-all text-text-2">
            <p>Send {found?.identity.operation_id ?? reference.operationId}</p>
            <p>Draft {reference.draftId}</p>
            {outcome.error ? <p role="alert">{outcome.error.message}</p> : null}
            {preview ? <p>{preview.reason}</p> : null}
          </div>
        </Details>
      </div>
      <Button
        variant="outline"
        size="sm"
        disabled={outcome.isFetching}
        onClick={() => void outcome.refetch()}
      >
        Check again
      </Button>
      {state === "unknown" && !outcome.data?.outcome?.recovery ? (
        preview?.evidence ? (
          <Button
            variant="outline"
            size="sm"
            disabled={recovering}
            onClick={() => void recover(preview.evidence)}
          >
            Finish sending
          </Button>
        ) : (
          <Button variant="outline" size="sm" disabled={recovering} onClick={() => void recover()}>
            See if it is safe to send
          </Button>
        )
      ) : null}
    </li>
  );
}

export function OrphanedDrafts() {
  const orphans = useQuery({ queryKey: orphanedDraftsQueryKey, queryFn: fetchOrphanedDrafts });
  const references = readSendReferences();
  const subjects = new Map((orphans.data ?? []).map((draft) => [draft.id, draft.subject.trim()]));
  for (const draft of orphans.data ?? []) {
    if (!references.some((reference) => reference.draftId === draft.id)) {
      references.push({
        binding: selectedWorkspace(),
        accountId: draft.account_id,
        draftId: draft.id,
        operationId: `draft:${draft.id}`,
      });
    }
  }
  const outcomes = useQueries({ queries: references.map(outcomeQuery) });
  const toCheck = references.flatMap((reference, index) => {
    const outcome = outcomes[index];
    return outcome && !outcome.isPending && outcome.data?.outcome?.state !== "accepted"
      ? [{ reference, outcome }]
      : [];
  });
  if (toCheck.length === 0) return null;
  return (
    <PageSection
      title="Messages to check"
      description="These may not have been sent. Check them before you write them again."
    >
      <ul aria-label="Messages to check">
        {toCheck.map(({ reference, outcome }) => (
          <OutcomeRow
            key={reference.operationId}
            reference={reference}
            outcome={outcome}
            subject={
              subjects.get(reference.draftId) ||
              (subjects.has(reference.draftId) ? "(no subject)" : "A message you sent")
            }
          />
        ))}
      </ul>
    </PageSection>
  );
}
