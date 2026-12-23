import { mxr } from "@/api/client";
import type { components } from "@/api/generated";

export type ClientKind =
  | "human"
  | "tui"
  | "cli"
  | "script"
  | "web"
  | "daemon"
  | "agent"
  | "mcp"
  | "assistant";
export type ActivityTier = "ephemeral" | "standard" | "important";

export type ActivityEntry = components["schemas"]["ActivityEntry"];

export interface ActivityFilter {
  since?: number | null;
  until?: number | null;
  account_id?: string | null;
  sources?: ClientKind[];
  actions?: string[];
  action_prefix?: string | null;
  target_kind?: string | null;
  target_id?: string | null;
  tiers?: ActivityTier[];
  query?: string | null;
  include_redacted?: boolean;
}

export interface FetchListParams {
  since?: number;
  until?: number;
  source?: ClientKind[];
  action?: string[];
  prefix?: string;
  tier?: ActivityTier[];
  query?: string;
  include_redacted?: boolean;
  limit?: number;
  cursor?: string;
}

function toQuery(params: FetchListParams) {
  return {
    since: params.since,
    until: params.until,
    source: params.source,
    action: params.action,
    prefix: params.prefix || undefined,
    tier: params.tier,
    query: params.query || undefined,
    include_redacted: params.include_redacted || undefined,
  };
}

export function fetchActivityList(params: FetchListParams = {}) {
  return mxr().get("/api/v1/admin/activity", {
    params: {
      query: {
        ...toQuery(params),
        limit: params.limit,
        cursor: params.cursor || undefined,
      },
    },
  });
}

export function fetchActivityCount(params: FetchListParams = {}) {
  return mxr().get("/api/v1/admin/activity/count", {
    params: { query: toQuery(params) },
  });
}

export async function redactActivity(
  ids: number[] | null,
  filter: ActivityFilter | null,
  dry_run: boolean,
) {
  return mxr().post("/api/v1/admin/activity/redact", {
    body: { ids: ids ?? [], filter: filter ?? null, dry_run },
  });
}

export async function pauseActivity(until_ts: number | null) {
  return mxr().post("/api/v1/admin/activity/pause", { body: { until_ts } });
}

export async function resumeActivity() {
  return mxr().post("/api/v1/admin/activity/resume", { body: {} });
}

export function formatTimestamp(ms: number): string {
  return new Date(ms).toLocaleString();
}
