import { mxr } from "@/api/client";
import type { components } from "@/api/generated";

export type Delivery = components["schemas"]["DeliveryData"];

export type DeliveryFilter = "active" | "delivered" | "all" | "dismissed";

export function fetchDeliveries(filter: DeliveryFilter, account?: string) {
  return mxr().get("/api/v1/mail/deliveries", {
    params: { query: { filter, account: account || undefined } },
  });
}

export function resolveDelivery(id: string) {
  return mxr().post("/api/v1/mail/deliveries/{delivery_id}/resolve", {
    params: { path: { delivery_id: id } },
  });
}

export function dismissDelivery(id: string) {
  return mxr().post("/api/v1/mail/deliveries/{delivery_id}/dismiss", {
    params: { path: { delivery_id: id } },
  });
}

export function reopenDelivery(id: string, expiresAt?: number) {
  return mxr().post("/api/v1/mail/deliveries/{delivery_id}/reopen", {
    params: { path: { delivery_id: id } },
    sendBefore: expiresAt,
  });
}

export function scanDeliveries(input: { sinceDays?: number; dryRun?: boolean } = {}) {
  return mxr().post("/api/v1/mail/deliveries/scan", {
    body: { since_days: input.sinceDays, dry_run: input.dryRun ?? false },
  });
}
