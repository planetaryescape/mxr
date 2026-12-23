import { mxr } from "@/api/client";

export function fetchWhois(entity: string, accountId?: string) {
  return mxr().get("/api/v1/mail/whois", {
    params: { query: { query: entity, account: accountId || undefined } },
  });
}

export function askArchive(question: string, limit?: number) {
  return mxr().post("/api/v1/mail/archive-ask", { body: { question, limit } });
}
