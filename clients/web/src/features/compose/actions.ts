import { FileText, Mail } from "lucide-react";
import { toast } from "sonner";

import { type AccountChoice, usualAccountId } from "@/features/accounts/usualAccount";
import { listCommitments } from "@/features/mailbox/api";
import { getActiveQueryClient } from "@/lib/queryClient";
import type { ActionBehavior } from "@/lib/actions/types";
import { useModals } from "@/state/modalStore";

import { composeKeyActions } from "./session/composeShortcuts";

function defaultAccountId(): string | null {
  const data = getActiveQueryClient()?.getQueryData<{ accounts?: AccountChoice[] }>(["accounts"]);
  return usualAccountId(data?.accounts);
}

function closePalette(): void {
  useModals.getState().setCommandPaletteOpen(false);
}

export const composeActions: ActionBehavior[] = [
  {
    id: "compose.draft-to",
    icon: Mail,
    run: () => {
      closePalette();
      useModals.getState().setComposeLauncherOpen(true);
    },
  },
  {
    id: "compose.show-commitments",
    icon: FileText,
    run: () => {
      closePalette();
      const accountId = defaultAccountId();
      if (!accountId) {
        toast.error("No account available");
        return;
      }
      listCommitments({ accountId, status: "open" })
        .then((result) => useModals.getState().openRightRail("commitments", result))
        .catch((error: Error) =>
          toast.error("Couldn't load your promises", { description: error.message }),
        );
    },
  },
  ...composeKeyActions,
];
