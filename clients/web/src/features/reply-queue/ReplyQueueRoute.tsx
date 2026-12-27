import { useMutation, useQuery } from "@tanstack/react-query";
import { Reply, X } from "lucide-react";
import { toast } from "sonner";

import { fetchReplyQueue, setReplyLater, type ReplyQueueMessage } from "./api";
import { useLowTide } from "@/features/low-tide/lowTideMemory";
import { invalidateMailQueries } from "@/features/mail-actions/mailMutations";
import { useProjectedGroups } from "@/features/mail-actions/pendingMailOps";
import { ListWithReader } from "@/features/mailbox/ListWithReader";
import { GoToInbox, PageEmpty } from "@/components/PageParts";
import { SweptClear } from "@/features/places/SweptClear";
import type { MessageRowView } from "@/features/mailbox/types";
import { shownShortcut } from "@/lib/actions/definition";
import { hasKeyboard } from "@/lib/actions/keyHints";
import { formatChord } from "@/lib/keys/chord";
import { plural } from "@/lib/format";
import { useKeymapVersion } from "@/state/keymapStore";

function howToAdd(): string {
  const key = shownShortcut("mail.snooze");
  return `${key && hasKeyboard() ? `Press ${formatChord(key)} on` : "Snooze"} a conversation and choose Reply later to add it here.`;
}

function toRow(message: ReplyQueueMessage): MessageRowView {
  return {
    id: message.id,
    kind: "message",
    thread_id: message.thread_id,
    provider_id: "",
    sender: message.from?.name?.trim() || message.from?.email || "Unknown sender",
    sender_detail: message.from?.email,
    subject: message.subject,
    snippet: message.snippet,
    date: message.date,
    date_label: "",
    date_full: message.date,
    date_relative: "",
    unread: false,
    starred: false,
    has_attachments: false,
  };
}

const LENS = { kind: "other" } as const;

export function ReplyQueueRoute() {
  useKeymapVersion();
  const queue = useQuery({ queryKey: ["reply-queue"], queryFn: fetchReplyQueue });
  const rows = (queue.data?.messages ?? []).map(toRow);
  const groups = useProjectedGroups(
    rows.length > 0 ? [{ id: "queue", label: "Waiting on your reply", rows }] : [],
    LENS,
  );
  const lowTide = useLowTide(
    "reply_queue",
    queue.isLoading || queue.isError,
    groups.some((group) => group.rows.length > 0),
  );
  const done = useMutation({
    mutationFn: (messageId: string) => setReplyLater(messageId, false),
    onSuccess: (_, messageId) => {
      toast.success("Out of the reply queue", {
        action: {
          label: "Undo",
          onClick: () => void setReplyLater(messageId, true).then(() => invalidateMailQueries()),
        },
      });
      void invalidateMailQueries();
    },
    onError: (error) => toast.error("Couldn't update the queue", { description: error.message }),
  });

  return (
    <ListWithReader
      basePath="/reply-queue"
      title="Reply later"
      purpose="Conversations you marked to answer."
      meta={rows.length > 0 ? plural(rows.length, "message") : null}
      groups={groups}
      scopeKey="reply-queue"
      rowGists
      status={queue}
      rowAction={{
        label: "Done",
        icon: X,
        describe: (row) => `Done with ${row.subject || "(no subject)"}`,
        run: (row) => done.mutate(row.id),
      }}
      empty={
        lowTide ? (
          <SweptClear place="Reply later" line="Low tide. Nobody's waiting on a reply.">
            {howToAdd()}
          </SweptClear>
        ) : (
          <PageEmpty
            framed
            icon={Reply}
            title="Nothing waiting on a reply"
            body={howToAdd()}
            action={<GoToInbox />}
          />
        )
      }
    />
  );
}
