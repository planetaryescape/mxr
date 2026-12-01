import { useCallback, useState } from "react";

import type { LampVia } from "@/components/Row";
import { listMotions } from "@/features/modes/listMotions";
import { useShortcutScope } from "@/hooks/useShortcutScope";
import { stripKeys } from "@/lib/actions/definition";
import { useScopeController } from "@/lib/keys/controllers";
import { usePageKeys } from "@/state/pageKeysStore";

const LIT_ID = "data-lit-id";

export function useLitRow(ids: readonly string[], onOpen?: (id: string) => void) {
  const [picked, setPicked] = useState<string | null>(null);
  const [via, setVia] = useState<LampVia>("key");
  const litId = picked !== null && ids.includes(picked) ? picked : (ids[0] ?? null);
  const at = litId === null ? -1 : ids.indexOf(litId);

  const move = (delta: number) => {
    const next = ids[Math.min(ids.length - 1, Math.max(0, at + delta))];
    if (next === undefined) return;
    setVia("key");
    setPicked(next);
    document
      .querySelector(`[${LIT_ID}="${CSS.escape(next)}"]`)
      ?.scrollIntoView({ block: "nearest" });
  };
  useShortcutScope("tool", ids.length > 0);
  useScopeController("tool", {
    down: () => move(1),
    up: () => move(-1),
    ...listMotions(move),
    ...(onOpen && litId !== null ? { open: () => onOpen(litId) } : {}),
  });
  usePageKeys(ids.length > 0 ? stripKeys("tool", onOpen ? [] : ["tool.open"]) : stripKeys("empty"));

  const rowProps = useCallback(
    (id: string) => ({
      lit: id === litId,
      via,
      [LIT_ID]: id,
      onPointerDownCapture: () => {
        setVia("pointer");
        setPicked(id);
      },
      onFocusCapture: () => {
        setPicked(id);
      },
    }),
    [litId, via],
  );
  return { rowProps };
}

export type LitRowProps = ReturnType<ReturnType<typeof useLitRow>["rowProps"]>;
