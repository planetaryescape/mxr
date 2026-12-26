import { keepPreviousData, type Query, useQuery } from "@tanstack/react-query";

import { mxr } from "@/api/client";
import type { components } from "@/api/generated";
import { useUiPrefs } from "@/state/uiPrefsStore";

type Schemas = components["schemas"];
export type RecordData = Schemas["RecordData"];
export type RecordLedger = Schemas["RecordLedgerData"];
export type RecordAnswer = Schemas["RecordAnswerData"];
export type RecordAnswerList = Schemas["RecordAnswerListData"];
export type RecordChange = Schemas["RecordChangeData"];
export type RecordExport = Schemas["RecordExportData"];
export type RecordField = Schemas["RecordFieldData"];
export type RecordKind = Schemas["RecordKindData"];
export type RecordFilter = Schemas["RecordFilterData"];
export type RecordEdit = Schemas["RecordEditData"];
export type RecordMoment = Schemas["RecordMomentData"];
export type RecordMonth = Schemas["RecordMonthData"];
export type RecordSubscriptions = Schemas["RecordSubscriptionsData"];
export type RecordSubscription = Schemas["RecordSubscriptionData"];

export const RECORDS_KEY = ["records"] as const;

const ACCOUNT_KEY_INDEX = RECORDS_KEY.length + 1;

function keepWithinAccount<T>(account: string) {
  return (
    previous: T | undefined,
    previousQuery: Query<T, Error, T, readonly unknown[]> | undefined,
  ) => (previousQuery?.queryKey[ACCOUNT_KEY_INDEX] === account ? previous : undefined);
}

export function ledgerQuery(
  account: string | null,
  filter: RecordFilter,
  page: { limit?: number; offset?: number } = {},
) {
  return {
    account: account || undefined,
    kind: filter.kinds?.join(",") || undefined,
    issuer: filter.issuer || undefined,
    year: filter.year ?? undefined,
    min_amount_minor: filter.min_amount_minor ?? undefined,
    max_amount_minor: filter.max_amount_minor ?? undefined,
    has_pdf: filter.has_pdf ?? undefined,
    checked: filter.checked ?? undefined,
    group: filter.group_id || undefined,
    limit: page.limit,
    offset: page.offset,
  };
}

export async function fetchLedger(
  account: string | null,
  filter: RecordFilter,
  limit?: number,
): Promise<RecordLedger> {
  const answer = await mxr().get("/api/v1/mail/records", {
    params: { query: ledgerQuery(account, filter, { limit }) },
  });
  return answer.ledger;
}

export function useLedger(filter: RecordFilter, limit?: number, enabled = true) {
  const account = useUiPrefs((s) => s.accountScope);
  return useQuery({
    queryKey: [...RECORDS_KEY, "ledger", account ?? "all", filter, limit ?? null],
    queryFn: () => fetchLedger(account, filter, limit),
    enabled,
    placeholderData: keepWithinAccount<RecordLedger>(account ?? "all"),
    staleTime: 15_000,
    refetchInterval: 30_000,
  });
}

export async function fetchSubscriptions(account: string | null): Promise<RecordSubscriptions> {
  const answer = await mxr().get("/api/v1/mail/records/subscriptions", {
    params: { query: { account: account || undefined } },
  });
  return answer.subscriptions;
}

export function useSubscriptions(enabled = true) {
  const account = useUiPrefs((s) => s.accountScope);
  return useQuery({
    queryKey: [...RECORDS_KEY, "subscriptions", account ?? "all"],
    queryFn: () => fetchSubscriptions(account),
    enabled,
    placeholderData: keepWithinAccount<RecordSubscriptions>(account ?? "all"),
    staleTime: 15_000,
    refetchInterval: 30_000,
  });
}

export async function fetchRecord(id: string): Promise<RecordData> {
  const answer = await mxr().get("/api/v1/mail/records/{record_id}", {
    params: { path: { record_id: id } },
  });
  return answer.record;
}

export function useRecord(id: string | null) {
  return useQuery({
    queryKey: [...RECORDS_KEY, "record", id],
    queryFn: () => fetchRecord(id ?? ""),
    enabled: Boolean(id),
    placeholderData: keepPreviousData,
  });
}

export interface AnswerListPage {
  list?: boolean;
  limit?: number;
}

export async function fetchAnswer(
  account: string | null,
  query: string,
  fallback: boolean,
  page: AnswerListPage = {},
): Promise<RecordAnswer> {
  const answer = await mxr().get("/api/v1/mail/records/answer", {
    params: {
      query: {
        q: query,
        fallback,
        account: account || undefined,
        list: page.list || undefined,
        list_limit: page.limit,
      },
    },
  });
  return answer.answer;
}

export function useAnswer(query: string, fallback = false, page: AnswerListPage = {}) {
  const account = useUiPrefs((s) => s.accountScope);
  const text = query.trim();
  const list = page.list ?? false;
  const limit = page.limit ?? null;
  return useQuery({
    queryKey: [...RECORDS_KEY, "answer", account ?? "all", text, fallback, list, limit],
    queryFn: () => fetchAnswer(account, text, fallback, { list, limit: limit ?? undefined }),
    enabled: text.length > 0,
    placeholderData: keepWithinAccount<RecordAnswer>(account ?? "all"),
    staleTime: 30_000,
  });
}

export async function setRecordField(
  id: string,
  edit: RecordEdit,
  options: {
    dryRun?: boolean;
    applyToSender?: boolean;
    expiresAt?: number;
  } = {},
): Promise<RecordChange> {
  const answer = await mxr().post("/api/v1/mail/records/{record_id}/field", {
    params: { path: { record_id: id } },
    sendBefore: options.expiresAt,
    body: {
      edit,
      apply_to_sender: options.applyToSender ?? false,
      dry_run: options.dryRun ?? false,
    },
  });
  return answer.change;
}

export async function dismissRecords(
  ids: string[],
  restore = false,
  dryRun = false,
  expiresAt?: number,
): Promise<RecordChange> {
  const answer = await mxr().post("/api/v1/mail/records/dismiss", {
    sendBefore: expiresAt,
    body: { record_ids: ids, restore, dry_run: dryRun },
  });
  return answer.change;
}

export async function fileRecord(
  messageId: string,
  dryRun: boolean,
  kind?: RecordKind,
): Promise<RecordChange> {
  const answer = await mxr().post("/api/v1/mail/records/file", {
    body: { message_id: messageId, kind, dry_run: dryRun },
  });
  return answer.change;
}

export async function exportRecords(
  account: string | null,
  filter: RecordFilter,
  dryRun: boolean,
): Promise<RecordExport> {
  const answer = await mxr().post("/api/v1/mail/records/export", {
    body: { account_id: account ?? undefined, filter, dry_run: dryRun },
  });
  return answer.export;
}
