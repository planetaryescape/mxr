import { mxr } from "@/api/client";
import type { components } from "@/api/generated";

type Schemas = components["schemas"];

export type AnalyticsRange = "7d" | "30d" | "90d" | "1y";
export type StorageGroupBy = "sender" | "mimetype" | "label";
export type ResponseDirection = "they_replied" | "i_replied";

export type StorageBucket = Schemas["StorageBucket"];
export type ResponseTimeSummary = Schemas["ResponseTimeSummary"];
export type WrappedSummary = Schemas["WrappedSummary"];

export type SubscriptionSummary = Schemas["SubscriptionSummaryView"];

export function rangeDays(range: AnalyticsRange): number {
  switch (range) {
    case "7d":
      return 7;
    case "30d":
      return 30;
    case "90d":
      return 90;
    case "1y":
      return 365;
  }
}

export function analyticsWindow(range: AnalyticsRange) {
  const until = Math.floor(Date.now() / 1000);
  return { since_unix: until - rangeDays(range) * 24 * 60 * 60, until_unix: until };
}

export function fetchStorageBreakdown(groupBy: StorageGroupBy = "sender", limit = 20) {
  return mxr().get("/api/v1/platform/analytics/storage-breakdown", {
    params: { query: { group_by: groupBy, limit } },
  });
}

export function fetchLargestMessages(limit = 25, sinceDays = 90) {
  return mxr().get("/api/v1/platform/analytics/largest-messages", {
    params: { query: { limit, since_days: sinceDays } },
  });
}

export function fetchStaleThreads(
  perspective: "mine" | "theirs" = "mine",
  olderThanDays = 14,
  withinDays = 180,
) {
  return mxr().get("/api/v1/platform/analytics/stale-threads", {
    params: {
      query: {
        perspective,
        older_than_days: olderThanDays,
        within_days: withinDays,
        limit: 50,
      },
    },
  });
}

export function fetchContactAsymmetry(limit = 40) {
  return mxr().get("/api/v1/platform/analytics/contact-asymmetry", {
    params: { query: { limit } },
  });
}

export function fetchContactDecay(limit = 40, thresholdDays = 30, maxLookbackDays = 365) {
  return mxr().get("/api/v1/platform/analytics/contact-decay", {
    params: {
      query: {
        threshold_days: thresholdDays,
        max_lookback_days: maxLookbackDays,
        limit,
      },
    },
  });
}

export function fetchResponseTime(sinceDays = 90, direction: ResponseDirection = "they_replied") {
  return mxr().get("/api/v1/platform/analytics/response-time", {
    params: { query: { since_days: sinceDays, direction } },
  });
}

export function fetchSubscriptions(account?: string) {
  return mxr().get("/api/v1/platform/subscriptions", {
    params: { query: { account: account || undefined } },
  });
}

export function unsubscribeSubscription(messageId: string) {
  return mxr().post("/api/v1/mail/actions/unsubscribe", {
    body: { message_id: messageId },
  });
}

export function fetchWrapped(range: AnalyticsRange) {
  return mxr().get("/api/v1/platform/analytics/wrapped", {
    params: { query: { ...analyticsWindow(range), label: "wrapped" } },
  });
}

function accountQuery(accountId: string | null) {
  return { account: accountId || undefined };
}

export function fetchCadenceDrift(accountId: string | null) {
  return mxr().get("/api/v1/platform/analytics/cadence-drift", {
    params: { query: accountQuery(accountId) },
  });
}

export function fetchCadenceWatchlist(accountId: string | null) {
  return mxr().get("/api/v1/platform/cadence/watch", {
    params: { query: accountQuery(accountId) },
  });
}

export function watchCadence(input: {
  accountId: string | null;
  email: string;
  expectedDays?: number | null;
  note?: string | null;
}) {
  return mxr().post("/api/v1/platform/cadence/watch", {
    body: {
      account_id: input.accountId ?? undefined,
      email: input.email,
      expected_days: input.expectedDays ?? undefined,
      note: input.note ?? undefined,
    },
  });
}

export function unwatchCadence(input: { accountId: string | null; email: string }) {
  return mxr().post("/api/v1/platform/cadence/unwatch", {
    body: { account_id: input.accountId ?? undefined, email: input.email },
  });
}

export function refreshAnalyticsContacts() {
  return mxr().post("/api/v1/platform/analytics/refresh-contacts");
}

export function rebuildAnalytics() {
  return mxr().post("/api/v1/platform/analytics/rebuild");
}
