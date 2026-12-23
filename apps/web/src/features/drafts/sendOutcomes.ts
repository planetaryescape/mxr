import { assertWorkspaceBinding, sameOwner, type WorkspaceBinding } from "@/lib/workspaceOwner";
import { mxr } from "@/api/client";
import type { components } from "@/api/generated";

export interface SendReference {
  binding?: WorkspaceBinding;
  operationId: string;
  accountId: string;
  draftId: string;
}
type SendOutcomeResponse = Extract<components["schemas"]["ResponseData"], { kind: "SendOutcome" }>;
export type SendRecovery = Extract<
  components["schemas"]["ResponseData"],
  { kind: "SendRecoveryPreview" | "SendReceipt" | "SendOutcome" }
>;
export type SendOutcome = NonNullable<SendOutcomeResponse["outcome"]>;
const STORAGE_KEY = "mxr-reviewed-sends";
function isReference(value: unknown): value is SendReference {
  return (
    typeof value === "object" &&
    value !== null &&
    "operationId" in value &&
    typeof value.operationId === "string" &&
    "accountId" in value &&
    typeof value.accountId === "string" &&
    "draftId" in value &&
    typeof value.draftId === "string"
  );
}
export function readSendReferences(): SendReference[] {
  const raw = localStorage.getItem(STORAGE_KEY);
  if (!raw) return [];
  try {
    const value: unknown = JSON.parse(raw);
    return Array.isArray(value) ? value.filter(isReference) : [];
  } catch {
    return [];
  }
}
export function retainSendReference(reference: SendReference): void {
  const references = readSendReferences().filter(
    (r) =>
      r.operationId !== reference.operationId ||
      JSON.stringify(r.binding) !== JSON.stringify(reference.binding),
  );
  localStorage.setItem(STORAGE_KEY, JSON.stringify([...references, reference]));
}
export function fetchSendOutcome(
  accountId: string,
  operationId: string,
  binding?: WorkspaceBinding,
): Promise<SendOutcomeResponse> {
  if (!binding)
    return Promise.reject(
      new Error(
        "Retained outcome has no workspace identity; reopen its original workspace and review explicitly",
      ),
    );
  assertWorkspaceBinding(binding);
  return mxr().get("/api/v1/mail/send-outcomes/{operation_id}", {
    params: {
      path: { operation_id: operationId },
      query: { account_id: accountId },
    },
    workspace: binding.workspace,
  });
}

export function recoverSendOutcome(
  reference: SendReference,
  evidenceSha256?: string,
): Promise<SendRecovery> {
  if (!reference.binding)
    return Promise.reject(new Error("Recovery requires the original workspace owner"));
  assertWorkspaceBinding(reference.binding);
  return mxr().post("/api/v1/mail/send-outcomes/{operation_id}/recover", {
    params: {
      path: { operation_id: reference.operationId },
      query: { account_id: reference.accountId },
    },
    workspace: reference.binding.workspace,
    body: {
      dry_run: evidenceSha256 === undefined,
      expected_evidence_sha256: evidenceSha256 ?? null,
    },
  });
}

export function operationAfterReview(
  defaultOperation: string,
  prior: SendOutcome | null | undefined,
): string {
  if (!prior) return defaultOperation;
  if (prior.state === "waiting")
    throw new Error(
      "This approved send is waiting for the provider and will retry automatically. Do not resend.",
    );
  if (prior.state === "unknown")
    throw new Error("Acceptance is uncertain. Check the send outcome; do not resend.");
  if (prior.state === "accepted") throw new Error("Provider already accepted this send.");
  return `${defaultOperation}:retry:${crypto.randomUUID()}`;
}
export async function prepareReviewedSend(reference: SendReference): Promise<SendReference> {
  const previous = readSendReferences()
    .toReversed()
    .find((r) => r.draftId === reference.draftId && r.accountId === reference.accountId);
  if (!reference.binding)
    throw new Error(
      "This reviewed send has no retained workspace owner; review explicitly before sending",
    );
  assertWorkspaceBinding(reference.binding);
  if (!previous) return reference;
  if (
    !previous.binding ||
    previous.binding.target !== reference.binding.target ||
    !sameOwner(previous.binding.workspace, reference.binding.workspace)
  )
    throw new Error(
      "A send outcome is retained for another or unknown workspace; return to its original workspace before continuing",
    );
  const { outcome } = await fetchSendOutcome(
    previous.accountId,
    previous.operationId,
    previous.binding,
  );
  return { ...reference, operationId: operationAfterReview(reference.operationId, outcome) };
}
