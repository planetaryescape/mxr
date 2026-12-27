import { mxr } from "@/api/client";

export function fetchAdminStatus() {
  return mxr().get("/api/v1/admin/status");
}

export function fetchDiagnostics() {
  return mxr().get("/api/v1/admin/diagnostics");
}

export function fetchBugReport() {
  return mxr().get("/api/v1/admin/diagnostics/bug-report");
}

export interface LogsParams {
  limit?: number;
  level?: string;
  search?: string;
}

export function fetchLogs(arg: number | LogsParams = 100) {
  const params: LogsParams = typeof arg === "number" ? { limit: arg } : arg;
  return mxr().get("/api/v1/admin/logs", {
    params: {
      query: {
        limit: params.limit,
        level: params.level || undefined,
        search: params.search || undefined,
      },
    },
  });
}

export interface EventLogEntry {
  timestamp: number;
  level: string;
  category: string;
  account_id?: string | null;
  message_id?: string | null;
  rule_id?: string | null;
  summary: string;
  details?: string | null;
}

export interface EventsParams {
  limit?: number;
  offset?: number;
  level?: string;
  category?: string;
  category_prefix?: string;
  since?: number;
  until?: number;
  search?: string;
}

function eventFilter(params: EventsParams) {
  return {
    level: params.level || undefined,
    category: params.category || undefined,
    category_prefix: params.category_prefix || undefined,
    since: params.since,
    until: params.until,
    search: params.search || undefined,
  };
}

export function fetchEvents(arg: number | EventsParams = 50) {
  const params: EventsParams = typeof arg === "number" ? { limit: arg } : arg;
  return mxr().get("/api/v1/admin/events", {
    params: {
      query: {
        ...eventFilter(params),
        limit: params.limit,
        offset: params.offset,
      },
    },
  });
}

export function fetchEventCount(params: EventsParams = {}) {
  return mxr().get("/api/v1/admin/events/count", {
    params: { query: eventFilter(params) },
  });
}

export function fetchEventCategories() {
  return mxr().get("/api/v1/admin/events/categories");
}

export const semanticProfiles = ["bge-small-en-v1.5", "multilingual-e5-small", "bge-m3"] as const;

export type SemanticProfile = (typeof semanticProfiles)[number];

export interface SemanticProfileRecord {
  profile: SemanticProfile;
  backend: string;
  model_revision: string;
  dimensions: number;
  status: "pending" | "ready" | "indexing" | "error";
  installed_at?: string | null;
  activated_at?: string | null;
  last_indexed_at?: string | null;
  progress_completed: number;
  progress_total: number;
  last_error?: string | null;
}

export interface SemanticStatusSnapshot {
  enabled: boolean;
  active_profile: SemanticProfile;
  profiles: SemanticProfileRecord[];
  runtime?: {
    queue_depth?: number;
    in_flight?: number;
    last_queue_wait_ms?: number | null;
    last_extract_ms?: number | null;
    last_embedding_prep_ms?: number | null;
    last_ingest_ms?: number | null;
    power_saving?: "slower" | "paused" | null;
  };
}

type SemanticStatusResponse =
  | { status: SemanticStatusSnapshot }
  | { snapshot: SemanticStatusSnapshot }
  | SemanticStatusSnapshot;

export function fetchSemanticStatus() {
  return mxr().get("/api/v1/platform/semantic/status");
}

export function semanticSnapshot(response: SemanticStatusResponse | undefined) {
  if (!response) return null;
  if ("status" in response) return response.status;
  if ("snapshot" in response) return response.snapshot;
  return response;
}

export function setSemanticEnabled(enabled: boolean) {
  return mxr().post("/api/v1/platform/semantic/enable", { body: { enabled } });
}

export function reindexSemantic() {
  return mxr().post("/api/v1/platform/semantic/reindex");
}

export function installSemanticProfile(profile: SemanticProfile) {
  return mxr().post("/api/v1/platform/semantic/profiles/install", {
    body: { profile },
  });
}

export function useSemanticProfile(profile: SemanticProfile) {
  return mxr().post("/api/v1/platform/semantic/profiles/use", {
    body: { profile },
  });
}

export function backfillSemantic() {
  return mxr().post("/api/v1/platform/semantic/backfill");
}
