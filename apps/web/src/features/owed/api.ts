import { mxr } from "@/api/client";
import type { components } from "@/api/generated";

export type OwedReplyRow = components["schemas"]["OwedReplyRowData"];

export const OWED_PAGE_LIMIT = 200;

export type OwedPeople = components["schemas"]["PeopleSplitData"];

export function fetchOwedReplies(account?: string | null) {
  return mxr().get("/api/v1/mail/owed", {
    params: {
      query: { limit: OWED_PAGE_LIMIT, account: account || undefined },
    },
  });
}
