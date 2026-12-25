import { toast } from "sonner";

import { invalidateMailQueries } from "@/features/mail-actions/mailQueryInvalidation";
import { claimUndo, offerUndo } from "@/features/mail-actions/mailUndo";
import { getActiveQueryClient } from "@/lib/queryClient";

import { setSenderKind, type SenderKind } from "./api";
import { correctionMessage } from "./placeCopy";

export interface SenderRef {
  accountId: string;
  senderEmail: string;
  label: string;
}

export async function correctSender(
  sender: SenderRef,
  kind: SenderKind | null,
  options: { announce?: boolean; expiresAt?: number } = {},
): Promise<boolean> {
  const qc = getActiveQueryClient();
  const claim = options.announce === false ? null : claimUndo();
  try {
    const set = await setSenderKind({
      ...sender,
      kind,
      expiresAt: options.expiresAt,
    });
    if (claim) {
      const previous = set.previous ?? null;
      claim.settle(
        offerUndo(
          "move-sender",
          correctionMessage(sender.label, kind),
          `sender-kind-${sender.accountId}-${sender.senderEmail}`,
          async (expiresAt) => {
            const undone = await correctSender(sender, previous, {
              announce: false,
              expiresAt,
            });
            if (undone) toast.success(correctionMessage(sender.label, previous));
            return undone;
          },
          claim.run,
        ),
      );
    }
    return true;
  } catch (caught) {
    claim?.settle(null);
    toast.error(`Couldn't move ${sender.label}`, {
      description: caught instanceof Error ? caught.message : String(caught),
    });
    return false;
  } finally {
    await invalidateMailQueries(qc).catch(() => undefined);
  }
}
