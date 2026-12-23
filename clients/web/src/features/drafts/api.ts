import { mxr } from "@/api/client";
import type { components } from "@/api/generated";

type Schemas = components["schemas"];

export type DraftSyncState = Schemas["DraftSyncState"];

export type DraftConflictResolution = "keep_local" | "keep_remote";

export type DraftConflictSnapshot = Schemas["DraftConflictSnapshot"];

export type DraftSyncInfo = Schemas["DraftSyncInfo"];

export type DraftSummary = Schemas["DraftSummaryView"];

export function fetchDrafts(): Promise<{ drafts: DraftSummary[] }> {
  return mxr().get("/api/v1/mail/drafts");
}

export async function fetchDraftSyncStatus(draftId: string): Promise<DraftSyncInfo | null> {
  const response = await mxr().get("/api/v1/mail/drafts/{draft_id}/sync-status", {
    params: { path: { draft_id: draftId } },
  });
  return response.status ?? null;
}

export function retryDraftSync(draftId: string) {
  return mxr().post("/api/v1/mail/drafts/{draft_id}/retry-sync", {
    params: { path: { draft_id: draftId } },
  });
}

export function resolveDraftConflict(
  draftId: string,
  resolution: DraftConflictResolution,
  expectedRevision?: number | null,
): Promise<unknown> {
  return mxr().post("/api/v1/mail/drafts/{draft_id}/resolve-conflict", {
    params: { path: { draft_id: draftId } },
    body: {
      resolution,
      expected_revision: expectedRevision ?? null,
    },
  });
}

export function deleteDraft(draft: DraftSummary): Promise<unknown> {
  if (draft.revision == null)
    return Promise.reject(
      new Error("Daemon does not support durable draft revisions; upgrade before deleting"),
    );
  return mxr().del("/api/v1/mail/drafts/{draft_id}/stored", {
    params: {
      path: { draft_id: draft.id },
      query: { expected_revision: draft.revision },
    },
  });
}

export type OrphanedDraft = Schemas["Draft"];

export async function fetchOrphanedDrafts(): Promise<OrphanedDraft[]> {
  const response = await mxr().get("/api/v1/mail/drafts/orphaned");
  return response.drafts ?? [];
}

export type ScheduledSend = Schemas["ScheduledSendData"];

export async function fetchScheduledSends(account: string | null): Promise<ScheduledSend[]> {
  const response = await mxr().get("/api/v1/mail/scheduled-sends", {
    params: { query: { account: account || undefined } },
  });
  return response.sends ?? [];
}

export function cancelScheduledSend(draftId: string): Promise<unknown> {
  return mxr().del("/api/v1/mail/scheduled-sends/{draft_id}", {
    params: { path: { draft_id: draftId } },
  });
}
