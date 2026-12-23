import { useQuery } from "@tanstack/react-query";

import { mxr } from "@/api/client";
import type { components } from "@/api/generated";
import { useUiPrefs } from "@/state/uiPrefsStore";
import type { AssistantLink } from "./links";

type Schemas = components["schemas"];
export type ThreadPreview = Schemas["ThreadPreviewData"];
export type PersonProfile = Schemas["PersonPageData"];

export async function fetchThreadPreview(threadId: string): Promise<ThreadPreview | null> {
  const answer = await mxr().post("/api/v1/mail/threads/previews", {
    body: { thread_ids: [threadId] },
  });
  return answer.previews[0] ?? null;
}

export async function fetchPersonProfile(
  account: string | null,
  person: string,
): Promise<PersonProfile> {
  const answer = await mxr().get("/api/v1/mail/people/page", {
    params: {
      query: { person, conversation: false, account: account || undefined },
    },
  });
  return answer.page;
}

export function useLinkPreview(link: AssistantLink, open: boolean) {
  const threadId = link.kind === "thread" ? link.thread_id : null;
  const thread = useQuery({
    queryKey: ["assistant-link-preview", "thread", threadId],
    queryFn: () => fetchThreadPreview(threadId ?? ""),
    enabled: open && threadId !== null,
    staleTime: 60_000,
  });
  const account = useUiPrefs((s) => s.accountScope);
  const personId = link.kind === "person" ? link.person_id : null;
  const person = useQuery({
    queryKey: ["assistant-link-preview", "person", account ?? "all", personId],
    queryFn: () => fetchPersonProfile(account, personId ?? ""),
    enabled: open && personId !== null,
    staleTime: 60_000,
  });
  return { thread: thread.data ?? null, person: person.data ?? null };
}
