import { toast } from "sonner";

import { openMailDialog } from "@/features/mail-actions/mailDialogStore";
import { getActiveQueryClient } from "@/lib/queryClient";

import { messageKindQuery, type MessageKindResponse } from "./api";

export function openMoveSenderForKind(kind: MessageKindResponse, senderLabel: string): void {
  openMailDialog({
    kind: "sender-kind",
    accountId: kind.account_id,
    senderEmail: kind.sender_email,
    senderLabel: senderLabel || kind.sender_email,
    current: kind.mail_kind,
  });
}

export async function openMoveSenderFor(messageId: string, senderLabel: string): Promise<void> {
  const query = messageKindQuery(messageId);
  try {
    const kind = await (getActiveQueryClient()?.fetchQuery(query) ?? query.queryFn());
    openMoveSenderForKind(kind, senderLabel);
  } catch (caught) {
    toast.error("Couldn't tell where this sender belongs", {
      description: caught instanceof Error ? caught.message : String(caught),
    });
  }
}
