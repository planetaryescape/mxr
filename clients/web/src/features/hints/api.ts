import type { QueryClient } from "@tanstack/react-query";

import { mxr } from "@/api/client";
import type { components } from "@/api/generated";
import { MODE_GUIDE_ROOT, type ModeGuide } from "@/features/modes/api";
import { getActiveQueryClient } from "@/lib/queryClient";

type Schemas = components["schemas"];
export type Hint = Schemas["HintData"];

export async function postNextTimeSeen(actionId: string): Promise<boolean> {
  const answer = await mxr().post("/api/v1/mail/hints/{hint}", {
    params: { path: { hint: `next-time.${actionId}` } },
    body: { seen: true },
  });
  return answer.kind === "HintSeen" && answer.newly_seen;
}

function cachedGuides(qc: QueryClient): [readonly unknown[], ModeGuide][] {
  return qc
    .getQueriesData<ModeGuide>({ queryKey: MODE_GUIDE_ROOT })
    .filter((entry): entry is [readonly unknown[], ModeGuide] => entry[1] !== undefined);
}

export function cachedHint(id: string): Hint | undefined {
  const qc = getActiveQueryClient();
  if (!qc) return undefined;
  for (const [, guide] of cachedGuides(qc)) {
    const hint = guide.hints.find((entry) => entry.id === id);
    if (hint) return hint;
  }
  return undefined;
}

function writeSeen(qc: QueryClient, id: string, seen: boolean): void {
  for (const [key, guide] of cachedGuides(qc)) {
    const at = guide.hints.findIndex((hint) => hint.id === id);
    const hint = guide.hints[at];
    if (!hint) continue;
    const hints = guide.hints.slice();
    hints[at] = { ...hint, seen };
    qc.setQueryData<ModeGuide>(key, { ...guide, hints });
  }
}

export async function postHintSeen(id: string): Promise<void> {
  const qc = getActiveQueryClient();
  if (qc) writeSeen(qc, id, true);
  try {
    const answer = await mxr().post("/api/v1/mail/hints/{hint}", {
      params: { path: { hint: id } },
      body: { seen: true },
    });
    if (!qc || answer.kind !== "ModeGuides") return;
    for (const [key, cached] of cachedGuides(qc)) {
      const fresh = answer.guides.find((guide) => guide.mode === cached.mode);
      if (fresh) qc.setQueryData(key, fresh);
    }
  } catch {
    if (qc) writeSeen(qc, id, false);
  }
}
