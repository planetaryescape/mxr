import { formatRelative } from "@/lib/format";

export interface SyncStatusRow {
  account_id: string;
  account_name?: string;
  healthy?: boolean;
  sync_in_progress?: boolean;
  last_success_at?: string | null;
  last_error?: string | null;
  consecutive_failures?: number;
}

export interface FeatureHealth {
  status?: string;
  reason?: string;
}

export interface Health {
  tone: "ok" | "warn" | "unknown";
  sentence: string;
}

export function syncRows(status: Record<string, unknown> | undefined): SyncStatusRow[] {
  return Array.isArray(status?.sync_statuses) ? (status.sync_statuses as SyncStatusRow[]) : [];
}

export function describeHealth(
  status: Record<string, unknown> | undefined,
  failed: boolean,
): Health {
  if (!status) {
    return failed
      ? { tone: "warn", sentence: "mxr isn't answering, so its health is unknown." }
      : { tone: "unknown", sentence: "Checking that mxr is healthy…" };
  }
  if (status.repair_required) {
    return { tone: "warn", sentence: "mxr needs a repair before you can rely on it." };
  }
  const rows = syncRows(status);
  const failing = rows.filter((row) => row.healthy === false && !row.sync_in_progress);
  if (failing.length > 0) {
    const names = failing.map((row) => row.account_name ?? row.account_id).join(", ");
    return { tone: "warn", sentence: `mxr is running, but it can't get new mail for ${names}.` };
  }
  if (status.degraded) {
    return { tone: "warn", sentence: "mxr is running, but part of it isn't working." };
  }
  const latest = rows
    .map((row) => row.last_success_at)
    .filter((at): at is string => Boolean(at))
    .toSorted()
    .at(-1);
  return {
    tone: "ok",
    sentence: latest
      ? `mxr is healthy. It last checked for mail ${formatRelative(latest)}.`
      : "mxr is healthy.",
  };
}

const FEATURE_NAMES: Record<string, string> = {
  commitments: "Promises and requests",
  draft_assist: "Help with drafts",
  humanizer: "Natural wording",
  relationship_profile: "Notes about people",
  search: "Search",
  semantic: "Search by meaning",
  summarize: "Summaries",
  voice_match: "Your writing style",
};

export const FEATURES = Object.values(FEATURE_NAMES);

export function featureName(id: string): string {
  const plain = id.replace(/_/g, " ");
  return FEATURE_NAMES[id] ?? plain.charAt(0).toUpperCase() + plain.slice(1);
}

export function featureState(status: string | undefined): string {
  switch (status) {
    case "healthy":
      return "Working";
    case "degraded":
      return "Partly working";
    case "disabled":
      return "Off";
    case "failed":
    case "unhealthy":
      return "Not working";
    default:
      return "Unknown";
  }
}
