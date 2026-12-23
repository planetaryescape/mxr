import { mxr } from "@/api/client";
import type { components } from "@/api/generated";

type Schemas = components["schemas"];
export type ThreadContext = Schemas["ThreadContextData"];
export type ThreadCounterparty = Schemas["ThreadCounterpartyData"];
export type ThreadGist = Schemas["ThreadGistData"];
export type ThreadAsk = Schemas["ThreadAskData"];
export type AiProvenance = Schemas["AiProvenanceData"];
export type ThreadPromise = Schemas["ThreadPromiseData"];

export type ThreadGistBatch = Schemas["ThreadGistBatchData"];
export type GistModel = Schemas["GistModelData"];

export const threadContextKey = (threadId: string) => ["thread", threadId, "context"] as const;
export const threadGistKey = (threadId: string, policy: string) =>
  ["thread", threadId, "gist", policy] as const;

export const isGistQuery = (query: { queryKey: readonly unknown[] }) =>
  query.queryKey[0] === "thread" && query.queryKey[2] === "gist";

export function threadContextQuery(threadId: string) {
  return {
    queryKey: threadContextKey(threadId),
    queryFn: () => fetchThreadContext(threadId),
    staleTime: 30_000,
    retry: false,
    retryOnMount: false,
  };
}

export function threadGistQuery(threadId: string, policy: string) {
  return {
    queryKey: threadGistKey(threadId, policy),
    queryFn: () => fetchThreadGist(threadId),
    staleTime: 5 * 60_000,
    retry: false,
  };
}

export async function fetchThreadContext(threadId: string): Promise<ThreadContext> {
  const response = await mxr().get("/api/v1/mail/threads/{thread_id}/context", {
    params: { path: { thread_id: threadId } },
  });
  return response.context;
}

export async function fetchThreadGist(threadId: string, refresh = false): Promise<ThreadGist> {
  const response = await mxr().get("/api/v1/mail/threads/{thread_id}/context/gist", {
    params: {
      path: { thread_id: threadId },
      query: { refresh: refresh || undefined },
    },
  });
  return response.gist;
}

export async function fetchThreadGists(
  threadIds: string[],
  generate: boolean,
  automated = false,
): Promise<ThreadGistBatch> {
  const response = await mxr().post("/api/v1/mail/gists", {
    body: {
      thread_ids: threadIds,
      generate,
      ...(automated ? { automated } : {}),
    },
  });
  return response.batch;
}
