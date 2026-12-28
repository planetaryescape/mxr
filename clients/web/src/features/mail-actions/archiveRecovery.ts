import { assertWorkspaceBinding, sameOwner, type WorkspaceBinding } from "@/lib/workspaceOwner";
import { captureWorkspaceBinding, DaemonUnavailableError, mxr, ownerOf } from "@/api/client";
import { getBridgeBaseUrl } from "@/lib/tokenStorage";
import type { components } from "@/api/generated";
import type { MutationResponse } from "@/features/mailbox/types";
import { plural } from "@/lib/format";
import { ArchiveUnsettledError } from "./archiveUnsettled";
import type { ReportProgress } from "./bulkProgress";

export type ArchiveOperation = components["schemas"]["ArchiveOperationData"] & {
  binding?: WorkspaceBinding;
  name?: string;
};
type Identity = components["schemas"]["ArchiveIdentityData"];
const PREFIX = "mxr.archive.operation.";
const CALLER = "mxr.archive.caller";
const ARCHIVE_WAIT_LIMIT_MS = 60_000;
const ARCHIVE_POLL_MS = 100;
const ARCHIVE_POLL_MAX_MS = 1_000;
const LARGE_ARCHIVE = 50;
const LARGE_ARCHIVE_POLL_MS = 500;
export const ARCHIVE_JOURNAL_CHANGED = "mxr-archive-journal-changed";
const watchedHere = new Set<string>();
const STATES = new Set(["pending", "unknown", "provider_succeeded", "completed", "not_executed"]);
function object(value: unknown): value is Record<string, unknown> {
  return !!value && typeof value === "object" && !Array.isArray(value);
}
function isOperation(value: unknown): value is ArchiveOperation {
  if (!object(value) || !object(value.identity) || !object(value.identity.workspace)) return false;
  const identity = value.identity;
  const workspace = value.identity.workspace;
  return (
    typeof identity.operation_id === "string" &&
    typeof identity.caller_id === "string" &&
    typeof workspace.workspace_id === "string" &&
    typeof workspace.recovery_generation === "string" &&
    typeof value.review_id === "string" &&
    typeof value.mutation_id === "string" &&
    typeof value.accepted === "boolean" &&
    typeof value.running === "boolean" &&
    typeof value.undo_available === "boolean" &&
    typeof value.started_at === "number" &&
    Array.isArray(value.items) &&
    value.items.every(
      (item: unknown) =>
        object(item) &&
        typeof item.message_id === "string" &&
        typeof item.account_id === "string" &&
        typeof item.provider_id === "string" &&
        typeof item.was_inbox === "boolean" &&
        typeof item.prior_flags_bits === "number" &&
        Array.isArray(item.prior_label_provider_ids) &&
        item.prior_label_provider_ids.every((label: unknown) => typeof label === "string") &&
        typeof item.state === "string" &&
        STATES.has(item.state) &&
        (item.reason == null || typeof item.reason === "string"),
    )
  );
}
function journalPrefix(target = getBridgeBaseUrl()): string {
  return `${PREFIX}${encodeURIComponent(target)}.`;
}
export function retainedArchives(): ArchiveOperation[] {
  const operations: ArchiveOperation[] = [];
  for (let index = 0; index < localStorage.length; index += 1) {
    const key = localStorage.key(index);
    if (!key?.startsWith(PREFIX)) continue;
    const raw = localStorage.getItem(key);
    const value: unknown = raw ? JSON.parse(raw) : null;
    if (!isOperation(value))
      throw new Error(
        "This browser's record of an earlier archive is damaged, so mxr can't check that archive.",
      );
    operations.push(value);
  }
  return operations.toSorted((a, b) => a.started_at - b.started_at);
}
export function retainedArchive(operationId: string): ArchiveOperation | undefined {
  try {
    return retainedArchives().find((operation) => operation.identity.operation_id === operationId);
  } catch {
    return undefined;
  }
}
export function awaitsPerson(operation: ArchiveOperation): boolean {
  return needsRecovery(operation) && !watchedHere.has(operation.identity.operation_id);
}
function needsRecovery(operation: ArchiveOperation): boolean {
  return (
    !operation.accepted ||
    operation.running ||
    operation.items.some((item) => item.state !== "completed")
  );
}
function forgetSettledArchives(): void {
  let retained: ArchiveOperation[];
  try {
    retained = retainedArchives();
  } catch {
    return;
  }
  for (const operation of retained) {
    if (needsRecovery(operation)) continue;
    localStorage.removeItem(
      `${journalPrefix(operation.binding?.target)}${operation.identity.operation_id}`,
    );
  }
}
export function retainArchive(operation: ArchiveOperation): void {
  const key = `${journalPrefix(operation.binding?.target)}${operation.identity.operation_id}`;
  const prior = localStorage.getItem(key);
  if (prior) {
    const stored: unknown = JSON.parse(prior);
    if (
      !isOperation(stored) ||
      JSON.stringify(stored.identity) !== JSON.stringify(operation.identity) ||
      stored.review_id !== operation.review_id
    ) {
      throw new Error(
        "This browser has a different record of the same archive, so mxr didn't change it.",
      );
    }
  }
  localStorage.setItem(
    `${journalPrefix(operation.binding?.target)}${operation.identity.operation_id}`,
    JSON.stringify(operation),
  );
  window.dispatchEvent(new Event(ARCHIVE_JOURNAL_CHANGED));
}
function callerId(): string {
  const existing = localStorage.getItem(CALLER);
  if (existing) return existing;
  const id = crypto.randomUUID();
  localStorage.setItem(CALLER, id);
  return id;
}
async function previewArchive(
  ids: string[],
  operationId: string,
  signal?: AbortSignal,
  name?: string,
): Promise<ArchiveOperation> {
  const binding = await captureWorkspaceBinding(signal);
  const identity: Identity = {
    operation_id: operationId,
    caller_id: callerId(),
    workspace: binding.workspace,
  };
  const response = await mxr().post("/api/v1/mail/archive-operations/preview", {
    workspace: ownerOf(binding),
    signal,
    body: {
      identity,
      mutation: {
        mutation: "Archive",
        message_ids: [...new Set(ids)].toSorted(),
      },
    },
  });
  if (response.kind !== "ArchiveOperation" || !isOperation(response.operation))
    throw new Error("Invalid Archive review response");
  const operation = { ...response.operation, binding, name };
  retainArchive(operation);
  return operation;
}
export async function queryArchive(
  operation: ArchiveOperation,
  signal?: AbortSignal,
): Promise<ArchiveOperation> {
  const binding = archiveBinding(operation);
  const response = await mxr().post("/api/v1/mail/archive-operations/query", {
    workspace: ownerOf(binding),
    signal,
    body: { identity: operation.identity },
  });
  if (response.kind !== "ArchiveOperation" || !isOperation(response.operation))
    throw new Error("Invalid Archive receipt response");
  const updated = { ...response.operation, binding, name: operation.name };
  retainArchive(updated);
  return updated;
}
export async function submitArchive(
  operation: ArchiveOperation,
  signal?: AbortSignal,
): Promise<ArchiveOperation> {
  const binding = archiveBinding(operation);
  retainArchive(operation);
  const response = await mxr().post("/api/v1/mail/archive-operations/submit", {
    workspace: ownerOf(binding),
    signal,
    body: {
      identity: operation.identity,
      review_id: operation.review_id,
      mutation: {
        mutation: "Archive",
        message_ids: operation.items.map((item) => item.message_id),
      },
    },
  });
  if (response.kind !== "ArchiveOperation" || !isOperation(response.operation))
    throw new Error("Invalid Archive acceptance response");
  const updated = { ...response.operation, binding, name: operation.name };
  retainArchive(updated);
  return updated;
}
function unsettledOverlap(operation: ArchiveOperation, requested: Set<string>): number {
  if (operation.accepted && !operation.running) return 0;
  return operation.items.filter(
    (item) =>
      requested.has(item.message_id) && item.state !== "completed" && item.state !== "not_executed",
  ).length;
}
function overlappingArchives(requested: Set<string>): ArchiveOperation[] {
  let retained: ArchiveOperation[];
  try {
    retained = retainedArchives();
  } catch {
    return [];
  }
  const target = getBridgeBaseUrl();
  return retained.filter(
    (operation) =>
      (operation.binding?.target ?? target) === target &&
      unsettledOverlap(operation, requested) > 0,
  );
}
async function refuseSecondArchive(
  candidates: ArchiveOperation[],
  requested: Set<string>,
  signal: AbortSignal,
): Promise<void> {
  const { workspace } = await captureWorkspaceBinding(signal);
  await Promise.all(
    candidates
      .filter((operation) => sameOwner(operation.identity.workspace, workspace))
      .map(async (retained) => {
        const current = await queryArchive(retained, signal);
        const overlap = unsettledOverlap(current, requested);
        if (overlap === 0) return;
        if (current.accepted && current.running)
          throw new Error(
            overlap === requested.size
              ? `${overlap === 1 ? "It is" : "They are"} already being archived.`
              : `${overlap} of these ${overlap === 1 ? "is" : "are"} already being archived. Try again in a moment.`,
          );
        throw new Error(
          `mxr isn't sure that your last archive of ${
            overlap === requested.size ? (overlap === 1 ? "it" : "them") : `${overlap} of these`
          } finished, so it didn't start another. Open Archive recovery to check it.`,
        );
      }),
  );
}
function withinLimit<T>(signal: AbortSignal, work: Promise<T>, expired: () => Error): Promise<T> {
  return new Promise<T>((resolve, reject) => {
    const expire = () => reject(expired());
    if (signal.aborted) expire();
    else signal.addEventListener("abort", expire, { once: true });
    work.then(resolve, (error: unknown) => (signal.aborted ? expire() : reject(error)));
  });
}
async function settleWithinLimit(
  wanted: string[] | ArchiveOperation,
  report?: ReportProgress,
  onStarted?: (operationId: string) => void,
  name?: string,
  onAccepted?: (operation: ArchiveOperation) => void,
): Promise<ArchiveOperation> {
  const limit = new AbortController();
  const { signal } = limit;
  const startLimit = () => window.setTimeout(() => limit.abort(), ARCHIVE_WAIT_LIMIT_MS);
  let timer = startLimit();
  let lastStates = "";
  function restartLimitOnProgress(receipt: ArchiveOperation): void {
    const states = receipt.items
      .map((item) => item.state)
      .filter((state) => state !== "pending")
      .join();
    if (states === lastStates || signal.aborted) return;
    lastStates = states;
    window.clearTimeout(timer);
    timer = startLimit();
  }
  const waited = `${ARCHIVE_WAIT_LIMIT_MS / 1000} seconds`;
  async function waitForOutcome(
    operation: ArchiveOperation,
    outcome: ArchiveOperation,
    seen: (receipt: ArchiveOperation) => void,
    pause = outcome.items.length > LARGE_ARCHIVE ? LARGE_ARCHIVE_POLL_MS : ARCHIVE_POLL_MS,
  ): Promise<ArchiveOperation> {
    seen(outcome);
    if (!outcome.running) return outcome;
    await new Promise<void>((resolve) => window.setTimeout(resolve, pause));
    signal.throwIfAborted();
    const next =
      outcome.items.length > LARGE_ARCHIVE ? pause : Math.min(pause * 1.5, ARCHIVE_POLL_MAX_MS);
    return waitForOutcome(operation, await queryArchive(operation, signal), seen, next);
  }
  const resumed = Array.isArray(wanted) ? null : wanted;
  const operationId = resumed?.identity.operation_id ?? crypto.randomUUID();
  async function review(ids: string[]): Promise<ArchiveOperation> {
    forgetSettledArchives();
    const requested = new Set(ids);
    const candidates = overlappingArchives(requested);
    if (candidates.length > 0) {
      await withinLimit(
        signal,
        refuseSecondArchive(candidates, requested, signal),
        () =>
          new Error(
            `mxr couldn't check your last archive of ${requested.size === 1 ? "it" : "them"} within ${waited}, so it didn't start another. Open Archive recovery to check it.`,
          ),
      );
    }
    const reviewed = await withinLimit(
      signal,
      previewArchive(ids, operationId, signal, name),
      () => new Error(`mxr didn't answer within ${waited}, so it didn't start this archive.`),
    );
    onStarted?.(operationId);
    return reviewed;
  }
  async function begin(operation: ArchiveOperation): Promise<ArchiveOperation> {
    if (!resumed) return submitArchive(operation, signal);
    const current = await queryArchive(operation, signal);
    return current.accepted ? current : submitArchive(operation, signal);
  }
  watchedHere.add(operationId);
  try {
    const operation = Array.isArray(wanted) ? await review(wanted) : wanted;
    let receipt = operation;
    try {
      return await withinLimit(
        signal,
        begin(operation).then((accepted) => {
          if (accepted.accepted && accepted.mutation_id) onAccepted?.(accepted);
          return waitForOutcome(operation, accepted, (seen) => {
            receipt = seen;
            restartLimitOnProgress(seen);
            report?.(completedItems(seen), seen.items.length);
          });
        }),
        () =>
          new ArchiveUnsettledError(
            receipt,
            lastStates ? `after ${waited} with no progress` : `after ${waited}`,
          ),
      );
    } catch (error) {
      if (error instanceof DaemonUnavailableError) {
        throw new ArchiveUnsettledError(receipt, "because the connection dropped");
      }
      throw error;
    }
  } finally {
    window.clearTimeout(timer);
    watchedHere.delete(operationId);
    window.dispatchEvent(new Event(ARCHIVE_JOURNAL_CHANGED));
  }
}
function describeIncomplete(items: ArchiveOperation["items"]): string {
  const stopped = items.filter((item) => item.state === "not_executed").length;
  const unsure = items.length - stopped;
  const reason = items.find((item) => item.reason)?.reason;
  return [
    stopped > 0 ? `${plural(stopped, "message")} did not change` : null,
    unsure > 0
      ? `${plural(unsure, "message")} may have changed: open Archive recovery to check`
      : null,
    reason?.replace(/\.$/, "") ?? null,
  ]
    .filter((part) => part !== null)
    .map((part) => `${part}.`)
    .join(" ");
}
function completedItems(operation: ArchiveOperation): number {
  return operation.items.filter((item) => item.state === "completed").length;
}
export function archiveOperationResponse(outcome: ArchiveOperation): MutationResponse {
  const succeeded = completedItems(outcome);
  const incomplete = outcome.items.filter((item) => item.state !== "completed");
  const error = incomplete.length > 0 ? describeIncomplete(incomplete) : undefined;
  return {
    ok: incomplete.length === 0,
    error,
    unsure: incomplete.some((item) => item.state !== "not_executed"),
    changedIds: outcome.items
      .filter((item) => item.state === "completed" && item.was_inbox)
      .map((item) => item.message_id),
    result: {
      requested: outcome.items.length,
      succeeded,
      unchanged: outcome.items.filter((item) => item.state === "completed" && !item.was_inbox)
        .length,
      skipped: 0,
      failed: incomplete.length,
      accounts: [...new Set(outcome.items.map((item) => item.account_id))].map((accountId) => {
        const items = outcome.items.filter((item) => item.account_id === accountId);
        return {
          account_id: accountId,
          account_name: accountId,
          succeeded: items.filter((item) => item.state === "completed").length,
          skipped: 0,
          failed: items.filter((item) => item.state !== "completed").length,
          error:
            items
              .filter((item) => item.state !== "completed")
              .map((item) => item.reason ?? "not confirmed")
              .join("; ") || undefined,
        };
      }),
      mutation_id: outcome.undo_available ? outcome.mutation_id : undefined,
    },
  };
}

export async function archiveMessagesRecoverably(
  wanted: string[] | ArchiveOperation,
  report?: ReportProgress,
  onStarted?: (operationId: string) => void,
  name?: string,
  onAccepted?: (operation: ArchiveOperation) => void,
): Promise<MutationResponse> {
  const outcome = await settleWithinLimit(wanted, report, onStarted, name, onAccepted);
  return archiveOperationResponse(outcome);
}

function archiveBinding(operation: ArchiveOperation): WorkspaceBinding {
  const binding = operation.binding ?? {
    target: getBridgeBaseUrl(),
    workspace: operation.identity.workspace,
  };
  assertWorkspaceBinding(binding);
  return binding;
}
