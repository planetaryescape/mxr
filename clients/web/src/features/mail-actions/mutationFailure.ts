import { createElement } from "react";
import { toast } from "sonner";
import { UNDO_TOAST_DURATION_MS, UndoLabel } from "@/components/ui/sonner";

import { requestAccountReauth } from "@/features/accounts/reauthRequest";
import type { AccountMutationResult, MutationResponse } from "@/features/mailbox/types";
import { getRuntimeNavigate } from "@/lib/actions/runtime";
import { plural } from "@/lib/format";
import { doneTitle, failureTitle, partialFailureTitle } from "./actionPastTense";
import { ArchiveUnsettledError } from "./archiveUnsettled";
import type { MailAction, MailActionPayload } from "./pendingMailOps";

class MutationFailureError extends Error {
  constructor(
    message: string,
    readonly response: MutationResponse,
  ) {
    super(message);
    this.name = "MutationFailureError";
  }
}

export function assertCompleted(response: MutationResponse, requested: number): void {
  if (!response.ok) throw new MutationFailureError(describeFailure(response, requested), response);
  const result = response.result;
  if (!result) return;
  if (result.succeeded === result.requested && result.skipped === 0 && result.failed === 0) return;
  throw new MutationFailureError(describeFailure(response, requested), response);
}

function describeFailure(response: MutationResponse, requestedFallback: number): string {
  if (response.error) return response.error;
  const result = response.result;
  if (!result) return "mxr refused the change.";
  const requested = result.requested || requestedFallback;
  const accountErrors =
    result.accounts
      ?.filter((account) => account.error)
      .map((account) => `${account.account_name}: ${account.error}`) ?? [];
  const summary =
    result.succeeded > 0
      ? `${plural(requested - result.succeeded, "message")} did not change`
      : "No messages changed";
  return accountErrors.length > 0 ? `${summary}. ${accountErrors.join("; ")}` : `${summary}.`;
}

export function failedResponse(error: Error): MutationResponse | null {
  return error instanceof MutationFailureError ? error.response : null;
}

const AUTH_RECOVERY_ERROR =
  /oauth|auth|token|invalid_client|invalid_grant|no sync provider configured|no sync-capable accounts configured|account unavailable/i;

function reauthableAccount(error: Error): AccountMutationResult | null {
  if (!(error instanceof MutationFailureError)) return null;
  return (
    error.response.result?.accounts?.find(
      (account) => account.error && account.account_id && AUTH_RECOVERY_ERROR.test(account.error),
    ) ?? null
  );
}

interface FailedChange {
  payload?: MailActionPayload;
  undo?: (() => Promise<boolean>) | null;
  requested?: number;
  name?: string;
  toastId?: string;
  conversations?: readonly (readonly string[])[];
}

function affectedConversations(
  conversations: readonly (readonly string[])[] | undefined,
  ids: readonly string[] | undefined,
): number | null {
  if (!conversations || conversations.length <= 1 || !ids) return null;
  const changedSet = new Set(ids);
  return conversations.filter((group) => group.some((id) => changedSet.has(id))).length;
}

export function announceFailure(
  action: MailAction,
  error: Error,
  { payload, undo, requested, name, toastId, conversations }: FailedChange = {},
): void {
  if (error instanceof ArchiveUnsettledError) {
    toast.warning(error.title, {
      id: error.operationId,
      description: error.message,
      duration: 60_000,
    });
    return;
  }
  const account = reauthableAccount(error);
  const response = failedResponse(error);
  const result = response?.result;
  const unchanged = result?.unchanged ?? 0;
  const changed = (result?.succeeded ?? 0) - unchanged;
  const partial = changed > 0;
  const total = (result?.requested || requested || 0) - unchanged;
  const partialTitle = response?.unsure ? doneTitle : partialFailureTitle;
  const snoozedConversations =
    action === "snooze" ? affectedConversations(conversations, response?.snoozedIds) : null;
  const partialObject =
    snoozedConversations !== null && conversations
      ? `${snoozedConversations.toLocaleString()} of ${plural(conversations.length, "conversation")}`
      : `${changed.toLocaleString()} of ${plural(total, "message")}`;
  const title = partial
    ? partialTitle(action, payload, partialObject)
    : failureTitle(action, payload, name ?? (total ? plural(total, "message") : "the messages"));
  const stillShown = toast.getToasts().some(({ id }) => id === toastId);
  const resolvedId = stillShown || (undo && toastId !== undefined) ? toastId : undefined;
  let shownId: string | number | undefined;
  const runUndo = undo
    ? () => {
        void undo().then((ok) => {
          if (ok && shownId !== undefined && shownId !== toastId) toast.dismiss(shownId);
        });
      }
    : undefined;
  shownId = toast[partial ? "warning" : "error"](title, {
    id: resolvedId,
    description: undo
      ? `${error.message.replace(/\.?$/, ".")} Press u to undo what changed.`
      : error.message,
    duration: undo ? UNDO_TOAST_DURATION_MS : undefined,
    action: runUndo
      ? { label: createElement(UndoLabel), onClick: runUndo }
      : account
        ? {
            label: `Re-authorize ${account.account_name}`,
            onClick: () => {
              requestAccountReauth(account.account_id);
              getRuntimeNavigate().navigate(`/accounts/${encodeURIComponent(account.account_id)}`);
            },
          }
        : undefined,
  });
}
