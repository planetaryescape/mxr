import { formatTime, startOfDay } from "@/lib/format";

import type { Delivery } from "./api";

const STATUS_LABELS: Record<string, string> = {
  ordered: "Ordered",
  info_received: "Label created",
  in_transit: "In transit",
  out_for_delivery: "Out for delivery",
  attempt_fail: "Delivery attempted",
  available_for_pickup: "Ready for pickup",
  delivered: "Delivered",
  exception: "Exception",
  returned: "Returned",
  expired: "Expired",
  cancelled: "Cancelled",
};

const ATTENTION = new Set(["exception", "attempt_fail", "returned", "expired", "cancelled"]);

const OWN_SPELLING: Record<string, string> = {
  arrowxl: "ArrowXL",
  auspost: "Australia Post",
  fedex: "FedEx",
  inpost: "InPost",
  lasership: "LaserShip",
  ontrac: "OnTrac",
  postnl: "PostNL",
  postnord: "PostNord",
  yunexpress: "YunExpress",
};

const IN_CAPITALS = new Set(
  "4px apc brt cdek cj cne ctt dhl dpd dsv dtdc dx gls nz pep sapo sf tnt ups usps".split(" "),
);

const dayFormat = new Intl.DateTimeFormat(undefined, {
  weekday: "short",
  month: "short",
  day: "numeric",
});

export function statusLabel(status: string): string {
  return STATUS_LABELS[status] ?? status;
}

export function statusTone(status: string): string {
  if (ATTENTION.has(status)) return "text-cue";
  return status === "delivered" ? "text-ok" : "text-text-2";
}

export function carrierName(carrier: string): string {
  return carrier
    .split(/[_\s]+/)
    .filter(Boolean)
    .map((word) => {
      const low = word.toLowerCase();
      if (IN_CAPITALS.has(low)) return low.toUpperCase();
      return OWN_SPELLING[low] ?? word[0]!.toUpperCase() + word.slice(1);
    })
    .join(" ");
}

export function deliveryTitle(delivery: Delivery): string {
  return delivery.merchant || (delivery.carrier ? carrierName(delivery.carrier) : "Package");
}

export function deliveryDay(delivery: Delivery): string | null {
  const delivered = moment(delivery.delivered_at);
  if (delivered) return dayFormat.format(delivered);
  const from = moment(delivery.eta_from);
  const until = moment(delivery.eta_until);
  if (!from && !until) return null;
  const fromTime = from && from.getTime() > startOfDay(from) ? formatTime(from) : null;
  if (!until) {
    return fromTime
      ? `Expected from ${dayFormat.format(from!)}, ${fromTime}`
      : `Expected from ${dayFormat.format(from!)}`;
  }
  const last = dayFormat.format(until);
  if (from && startOfDay(from) < startOfDay(until)) {
    return fromTime
      ? `Expected from ${dayFormat.format(from)}, ${fromTime} to ${last}`
      : `Expected ${dayFormat.format(from)} to ${last}`;
  }
  if (isEndOfDay(until)) {
    return from && from.getTime() > startOfDay(from)
      ? `Expected ${last}, after ${formatTime(from)}`
      : `Expected ${last}`;
  }
  return from
    ? `Expected ${last}, ${formatTime(from)} to ${formatTime(until)}`
    : `Expected ${last}, by ${formatTime(until)}`;
}

function moment(value: string | null | undefined): Date | null {
  const date = value ? new Date(value) : null;
  return date && !Number.isNaN(date.getTime()) ? date : null;
}

function isEndOfDay(date: Date): boolean {
  return date.getHours() === 23 && date.getMinutes() === 59;
}
