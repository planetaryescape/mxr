import { useQuery } from "@tanstack/react-query";

import { mxr } from "@/api/client";
import type { components } from "@/api/generated";
import { useUiPrefs } from "@/state/uiPrefsStore";

type Schemas = components["schemas"];
export type Rail = Schemas["RailData"];
export type RailEntry = Schemas["RailEntryData"];
export type RailLink = Schemas["RailLinkData"];

export const RAIL_PATHS: Record<string, string> = {
  now: "/now",
  messages: "/messages",
  todo: "/todos",
  updates: "/notices",
  reading: "/newsletters",
  archive: "/records",
  inbox: "/m/inbox",
};

export function railKey(account: string | null) {
  return ["rail", account ?? "all"] as const;
}

export async function fetchRail(account: string | null): Promise<Rail> {
  return (
    await mxr().get("/api/v1/mail/rail", {
      params: { query: { account: account || undefined } },
    })
  ).rail;
}

export function useRailQuery() {
  const account = useUiPrefs((s) => s.accountScope);
  return useQuery({
    queryKey: railKey(account),
    queryFn: () => fetchRail(account),
    staleTime: 15_000,
    refetchInterval: 60_000,
  });
}

export function railCount(entry: RailEntry): { value: number; badge: boolean } | null {
  if (entry.badge != null && entry.badge > 0) return { value: entry.badge, badge: true };
  if ((entry.id === "todo" || entry.id === "messages") && entry.count != null && entry.count > 0) {
    return { value: entry.count, badge: false };
  }
  return null;
}
