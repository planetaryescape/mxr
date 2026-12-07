import { apiFetch } from "@/api/client";

export type DraftSyncState = "local_only" | "syncing" | "synced" | "failed" | "conflicted";

export type DraftConflictResolution = "keep_local" | "keep_remote";

export interface DraftConflictSnapshot {
  remote_revision?: string | null;
  remote_deleted?: boolean;
  remote_sent?: boolean;
  detected_at: string;
  subject?: string | null;
  to?: { name: string | null; email: string }[];
  cc?: { name: string | null; email: string }[];
  bcc?: { name: string | null; email: string }[];
  body_text?: string | null;
  body_html?: string | null;
  attachment_names?: string[];
}

export interface DraftSyncInfo {
  draft_id: string;
  account_id: string;
  state: DraftSyncState;
  provider_draft_id?: string | null;
  provider_draft_revision?: string | null;
  synced_local_revision?: number | null;
  last_synced_at?: string | null;
  sync_error?: string | null;
  conflict?: DraftConflictSnapshot | null;
}

export interface DraftSummary {
  id: string;
  revision?: number | null;
  account_id: string;
  subject: string;
  recipients: string;
  updated_at: string;
  updated_at_label: string;
  updated_at_full: string;
  updated_at_relative: string;
  attachment_count: number;
  content_kind: "markdown" | "html" | string;
  inline_asset_count: number;
  send_at?: string | null;
  sync_state?: DraftSyncState;
  provider_draft_id?: string | null;
  last_synced_at?: string | null;
  sync_error?: string | null;
  conflict?: DraftConflictSnapshot | null;
}

export function fetchDrafts(): Promise<{ drafts: DraftSummary[] }> {
  return apiFetch<{ drafts: DraftSummary[] }>("/api/v1/mail/drafts");
}

export async function fetchDraftSyncStatus(draftId: string): Promise<DraftSyncInfo | null> {
  const response = await apiFetch<{ status?: DraftSyncInfo }>(
    `/api/v1/mail/drafts/${encodeURIComponent(draftId)}/sync-status`,
  );
  return response.status ?? null;
}

export function retryDraftSync(draftId: string): Promise<{ status?: DraftSyncInfo }> {
  return apiFetch<{ status?: DraftSyncInfo }>(
    `/api/v1/mail/drafts/${encodeURIComponent(draftId)}/retry-sync`,
    { method: "POST" },
  );
}

export function resolveDraftConflict(
  draftId: string,
  resolution: DraftConflictResolution,
  expectedRevision?: number | null,
): Promise<unknown> {
  return apiFetch<unknown>(`/api/v1/mail/drafts/${encodeURIComponent(draftId)}/resolve-conflict`, {
    method: "POST",
    body: JSON.stringify({
      resolution,
      expected_revision: expectedRevision ?? null,
    }),
  });
}

export function deleteDraft(draft: DraftSummary): Promise<{ ok: boolean }> {
  if (draft.revision == null)
    return Promise.reject(
      new Error("Daemon does not support durable draft revisions; upgrade before deleting"),
    );
  return apiFetch<{ ok: boolean }>(
    `/api/v1/mail/drafts/${draft.id}/stored?expected_revision=${draft.revision}`,
    {
      method: "DELETE",
    },
  );
}

export interface OrphanedDraft {
  id: string;
  account_id: string;
  subject: string;
  to: { name: string | null; email: string }[];
  updated_at: string;
}

export async function fetchOrphanedDrafts(): Promise<OrphanedDraft[]> {
  const response = await apiFetch<{ drafts?: OrphanedDraft[] }>("/api/v1/mail/drafts/orphaned");
  return response.drafts ?? [];
}

export interface ScheduledSend {
  draft_id: string;
  account_id: string;
  send_at: string;
  subject: string;
  to: { name: string | null; email: string }[];
  cc: { name: string | null; email: string }[];
  bcc: { name: string | null; email: string }[];
  last_attempt_at: string | null;
  last_attempt_outcome: "sent" | "blocked" | "failed" | "interrupted" | "uncertain" | null;
}

export async function fetchScheduledSends(account: string | null): Promise<ScheduledSend[]> {
  const query = account ? `?account=${encodeURIComponent(account)}` : "";
  const response = await apiFetch<{ sends?: ScheduledSend[] }>(
    `/api/v1/mail/scheduled-sends${query}`,
  );
  return response.sends ?? [];
}

export function cancelScheduledSend(draftId: string): Promise<unknown> {
  return apiFetch<unknown>(`/api/v1/mail/scheduled-sends/${encodeURIComponent(draftId)}`, {
    method: "DELETE",
  });
}
