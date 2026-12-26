import { Shield } from "lucide-react";
import { toast } from "sonner";

import { getActiveQueryClient } from "@/lib/queryClient";
import type { ActionBehavior } from "@/lib/actions/types";
import { useModals } from "@/state/modalStore";

import { backfillSemantic, reindexSemantic, semanticSnapshot, setSemanticEnabled } from "./api";

function semanticEnabledFromCache(): boolean {
  const client = getActiveQueryClient();
  if (!client) return false;
  const cached = client.getQueryData(["diagnostics", "semantic"]);
  const snapshot = semanticSnapshot(cached as Parameters<typeof semanticSnapshot>[0]);
  if (!snapshot || typeof snapshot !== "object") return false;
  return (snapshot as { enabled?: boolean }).enabled === true;
}

function closePalette(): void {
  useModals.getState().setCommandPaletteOpen(false);
}

export const diagnosticsActions: ActionBehavior[] = [
  {
    id: "semantic.backfill",
    icon: Shield,
    run: () => {
      closePalette();
      backfillSemantic()
        .then(() => toast.success("Preparing the missing emails"))
        .catch((error: Error) =>
          toast.error("Couldn't prepare your emails", { description: error.message }),
        );
    },
  },
  {
    id: "semantic.enable",
    icon: Shield,
    when: () => !semanticEnabledFromCache(),
    run: () => {
      closePalette();
      setSemanticEnabled(true)
        .then(() => toast.success("Search by meaning is on"))
        .catch((error: Error) =>
          toast.error("Couldn't change search by meaning", { description: error.message }),
        );
    },
  },
  {
    id: "semantic.disable",
    icon: Shield,
    when: () => semanticEnabledFromCache(),
    run: () => {
      closePalette();
      setSemanticEnabled(false)
        .then(() => toast.success("Search by meaning is off"))
        .catch((error: Error) =>
          toast.error("Couldn't change search by meaning", { description: error.message }),
        );
    },
  },
  {
    id: "semantic.reindex",
    icon: Shield,
    run: () => {
      closePalette();
      reindexSemantic()
        .then(() => toast.success("Preparing all your emails again"))
        .catch((error: Error) =>
          toast.error("Couldn't prepare your emails", { description: error.message }),
        );
    },
  },
];
