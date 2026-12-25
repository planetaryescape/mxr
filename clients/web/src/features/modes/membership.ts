import { useQuery } from "@tanstack/react-query";

import { mxr } from "@/api/client";
import type { components } from "@/api/generated";
import { inReaderClock } from "@/lib/readerClock";

type Schemas = components["schemas"];
export type ThreadModes = Schemas["ThreadModesData"];
export type ModeMembership = Schemas["ModeMembershipData"];
export type ModeKind = Schemas["ModeKindData"];
export type ScreenerQuestion = Schemas["ScreenerQuestionData"];

export const MEMBERSHIP_MAX_THREADS = 100;

export const MEMBERSHIP_KEY = ["mode-membership"] as const;

const MEMBERSHIP_EVIDENCE_LIMIT = 0;

export async function fetchMembership(threadId: string): Promise<ThreadModes | null> {
  const answer = await mxr().get("/api/v1/mail/modes/membership", {
    params: {
      query: { thread_id: threadId, limit: MEMBERSHIP_EVIDENCE_LIMIT },
    },
  });
  return answer.threads[0] ?? null;
}

export async function fetchMemberships(threadIds: readonly string[]): Promise<ThreadModes[]> {
  const chunks: string[][] = [];
  for (let at = 0; at < threadIds.length; at += MEMBERSHIP_MAX_THREADS) {
    chunks.push(threadIds.slice(at, at + MEMBERSHIP_MAX_THREADS));
  }
  const answers = await Promise.all(
    chunks.map((chunk) =>
      mxr().post("/api/v1/mail/modes/membership", {
        body: { thread_ids: chunk, limit: MEMBERSHIP_EVIDENCE_LIMIT },
      }),
    ),
  );
  return answers.flatMap((answer) => answer.threads);
}

export function useThreadModes(threadId: string | null | undefined) {
  return useQuery({
    queryKey: [...MEMBERSHIP_KEY, "thread", threadId ?? ""],
    queryFn: () => fetchMembership(threadId!),
    enabled: Boolean(threadId),
    staleTime: 15_000,
  });
}

export function useThreadModesMap(threadIds: readonly string[]) {
  const sorted = [...new Set(threadIds)].toSorted();
  return useQuery({
    queryKey: [...MEMBERSHIP_KEY, "many", sorted.join(",")],
    queryFn: async () => new Map((await fetchMemberships(sorted)).map((t) => [t.thread_id, t])),
    enabled: sorted.length > 0,
    staleTime: 15_000,
  });
}

function inReaderTimes(entry: ThreadModes["modes"][number]): ThreadModes["modes"][number] {
  return {
    ...entry,
    reason: inReaderClock(entry.reason, entry.clock_times),
    also_in: inReaderClock(entry.also_in, entry.clock_times),
  };
}

export function otherModes(modes: ThreadModes | null | undefined, here: ModeKind | null) {
  return modes?.modes.filter((entry) => entry.mode !== here).map(inReaderTimes) ?? [];
}
