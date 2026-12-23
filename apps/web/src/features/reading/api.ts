import { useQuery } from "@tanstack/react-query";

import { mxr } from "@/api/client";
import type { components } from "@/api/generated";
import { useUiPrefs } from "@/state/uiPrefsStore";

type Schemas = components["schemas"];
export type ReadingEdition = Schemas["ReadingEditionData"];
export type ReadingItem = Schemas["ReadingItemData"];
export type ReadingLink = Schemas["ReadingLinkData"];
export type ReadingBand = Schemas["ReadingBandGroupData"];
export type ReadingDetail = Schemas["ReadingItemDetailData"];
export type ReadingFetch = Schemas["ReadingFetchData"];
export type ReadingHighlight = Schemas["ReadingHighlightData"];
export type ReadingSource = Schemas["ReadingSourceData"];
export type ReadingParagraph = Schemas["ReadingParagraphData"];
export type ReadingUnsubscribe = Schemas["ReadingUnsubscribeData"];
export type MarginaliaStatus = Schemas["MarginaliaStatusData"];
export type MarginaliaSend = Schemas["MarginaliaSendData"];
export type MarginaliaSync = Schemas["MarginaliaSyncData"];

type ChangedResponse = Extract<Schemas["ResponseData"], { kind: "ReadingHighlightChanged" }>;
export type ReadingHighlightChange = ChangedResponse["change"];

export const READING_KEY = ["reading"] as const;

export async function fetchEdition(account: string | null, markVisit: boolean) {
  const answer = await mxr().get("/api/v1/mail/reading", {
    params: {
      query: {
        account: account || undefined,
        mark_visit: markVisit || undefined,
      },
    },
  });
  return answer.edition;
}

export async function fetchItem(key: string): Promise<ReadingDetail> {
  const answer = await mxr().get("/api/v1/mail/reading/items/{item_key}", {
    params: { path: { item_key: key } },
  });
  return answer.item;
}

export function setLater(keys: string[], later: boolean, dryRun = false, expiresAt?: number) {
  return mxr().post("/api/v1/mail/reading/later", {
    sendBefore: expiresAt,
    body: { item_keys: keys, later, dry_run: dryRun },
  });
}

export function recordEngagement(input: {
  itemKey: string;
  opened?: boolean;
  dwellMs?: number;
  progress?: number;
}) {
  return mxr().post("/api/v1/mail/reading/engagement", {
    body: {
      item_key: input.itemKey,
      opened: input.opened ?? false,
      dwell_ms: Math.max(0, Math.round(input.dwellMs ?? 0)),
      progress: Math.min(1, Math.max(0, input.progress ?? 0)),
    },
  });
}

export async function fetchArticle(key: string, refresh = false): Promise<ReadingFetch> {
  const answer = await mxr().post("/api/v1/mail/reading/items/{item_key}/article", {
    params: { path: { item_key: key } },
    body: { refresh },
  });
  return answer.fetch;
}

export async function saveHighlight(input: {
  itemKey: string;
  quote: string;
  view: "issue" | "article";
  note?: string;
  paragraph?: number | null;
}): Promise<ReadingHighlight> {
  const answer = await mxr().post("/api/v1/mail/reading/highlights", {
    body: {
      item_key: input.itemKey,
      quote: input.quote,
      view: input.view,
      note: input.note,
      paragraph: input.paragraph ?? undefined,
    },
  });
  return answer.highlight;
}

export async function updateHighlightNote(
  id: string,
  note: string,
  dryRun = false,
): Promise<ReadingHighlightChange> {
  const answer = await mxr().post("/api/v1/mail/reading/highlights/{id}/note", {
    params: { path: { id } },
    body: { note, dry_run: dryRun },
  });
  return answer.change;
}

export async function removeHighlightRequest(
  id: string,
  dryRun = false,
): Promise<ReadingHighlightChange> {
  const answer = await mxr().post("/api/v1/mail/reading/highlights/{id}/remove", {
    params: { path: { id } },
    body: { dry_run: dryRun },
  });
  return answer.change;
}

export function fetchHighlights(account: string | null) {
  return mxr().get("/api/v1/mail/reading/highlights", {
    params: { query: { account: account || undefined } },
  });
}

export async function setSource(input: {
  accountId: string;
  senderEmail: string;
  originalLayout?: boolean;
  dismissUnsubscribeOffer?: boolean;
}): Promise<ReadingSource> {
  const answer = await mxr().post("/api/v1/mail/reading/sources", {
    body: {
      account_id: input.accountId,
      sender_email: input.senderEmail,
      original_layout: input.originalLayout,
      dismiss_unsubscribe_offer: input.dismissUnsubscribeOffer ?? false,
    },
  });
  return answer.source;
}

export const MARGINALIA_KEY = [...READING_KEY, "marginalia"] as const;

export async function fetchMarginaliaStatus(): Promise<MarginaliaStatus> {
  return (await mxr().get("/api/v1/mail/reading/marginalia")).status;
}

export async function setMarginaliaConnection(
  connection: { url: string; token: string } | null,
): Promise<MarginaliaStatus> {
  const answer = await mxr().post("/api/v1/mail/reading/marginalia", {
    body: { connection },
  });
  return answer.status;
}

export async function sendToMarginalia(key: string, dryRun = false): Promise<MarginaliaSend> {
  const answer = await mxr().post("/api/v1/mail/reading/items/{item_key}/marginalia", {
    params: { path: { item_key: key } },
    body: { dry_run: dryRun },
  });
  return answer.send;
}

export async function syncMarginaliaHighlights(key?: string): Promise<MarginaliaSync> {
  const answer = await mxr().post("/api/v1/mail/reading/marginalia/highlights", {
    body: key ? { item_key: key } : {},
  });
  return answer.sync;
}

export function useMarginaliaStatus() {
  return useQuery({
    queryKey: MARGINALIA_KEY,
    queryFn: fetchMarginaliaStatus,
    staleTime: 60_000,
  });
}

export function useItemQuery(key: string | undefined) {
  return useQuery({
    queryKey: [...READING_KEY, "item", key ?? ""],
    queryFn: () => fetchItem(key ?? ""),
    enabled: Boolean(key),
    staleTime: 30_000,
  });
}

export function useAccountScope(): string | null {
  return useUiPrefs((s) => s.accountScope);
}
