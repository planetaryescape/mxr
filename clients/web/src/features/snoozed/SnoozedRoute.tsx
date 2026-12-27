import { useMutation, useQuery } from "@tanstack/react-query";
import { AlarmClock, AlarmClockOff } from "lucide-react";
import { toast } from "sonner";

import { invalidateMailQueries } from "@/features/mail-actions/mailMutations";
import { useProjectedGroups } from "@/features/mail-actions/pendingMailOps";
import { fetchSnoozed, unsnoozeMessage, type SnoozedEntry } from "@/features/mailbox/api";
import { ListWithReader } from "@/features/mailbox/ListWithReader";
import { GoToInbox, PageEmpty } from "@/components/PageParts";
import { shownShortcut } from "@/lib/actions/definition";
import { hasKeyboard } from "@/lib/actions/keyHints";
import { formatChord } from "@/lib/keys/chord";
import type { MessageRowView } from "@/features/mailbox/types";
import { formatLongDate, formatRelative, plural } from "@/lib/format";
import { useKeymapVersion } from "@/state/keymapStore";

import { SnoozedTodos, useSnoozedTodos } from "./SnoozedTodos";

export function snoozedEmptyBody(): string {
  const key = shownShortcut("mail.snooze");
  return `${key && hasKeyboard() ? `Press ${formatChord(key)} on` : "Snooze"} a conversation to send it away until later.`;
}

function toRows(entries: SnoozedEntry[]): MessageRowView[] {
  const byThread = new Map<string, SnoozedEntry[]>();
  for (const entry of entries) {
    const key = entry.thread_id ?? entry.message_id;
    byThread.set(key, [...(byThread.get(key) ?? []), entry]);
  }
  return [...byThread.entries()]
    .map(([threadId, group]) => {
      const sorted = group.toSorted((a, b) => a.wake_at.localeCompare(b.wake_at));
      const first = sorted[0]!;
      return {
        id: first.message_id,
        kind: sorted.length > 1 ? "thread" : "message",
        message_ids: sorted.map((entry) => entry.message_id),
        message_count: sorted.length,
        thread_id: threadId,
        provider_id: "",
        sender: first.sender ?? "",
        subject: first.subject ?? "(no subject)",
        snippet: `Back ${formatRelative(first.wake_at)}`,
        date: first.wake_at,
        date_label: "",
        date_full: formatLongDate(first.wake_at),
        date_relative: "",
        unread: sorted.some((entry) => entry.unread),
        starred: false,
        has_attachments: sorted.some((entry) => entry.has_attachments),
      };
    })
    .toSorted((a, b) => a.date.localeCompare(b.date));
}

const LENS = { kind: "other" } as const;

export function SnoozedRoute() {
  useKeymapVersion();
  const snoozed = useQuery({ queryKey: ["snoozed"], queryFn: fetchSnoozed });
  const todos = useSnoozedTodos();
  const rows = toRows(snoozed.data?.snoozed ?? []);
  const groups = useProjectedGroups(
    rows.length > 0 ? [{ id: "snoozed", label: "Waking soonest first", rows }] : [],
    LENS,
  );
  const wake = useMutation({
    mutationFn: (ids: string[]) => Promise.all(ids.map((id) => unsnoozeMessage(id))),
    onSuccess: () => {
      toast.success("Back in your inbox");
      void invalidateMailQueries();
    },
    onError: (error) => toast.error("Couldn't wake it", { description: error.message }),
  });
  return (
    <ListWithReader
      basePath="/snoozed"
      title="Snoozed"
      purpose="Mail and to-dos you sent away until later."
      toolbar={todos.length > 0 ? <SnoozedTodos todos={todos} /> : undefined}
      meta={rows.length > 0 ? plural(rows.length, "conversation") : null}
      groups={groups}
      scopeKey="snoozed"
      status={snoozed}
      rowAction={{
        label: "Wake now",
        icon: AlarmClockOff,
        describe: (row) => `Wake ${row.subject} now`,
        run: (row) => wake.mutate(row.message_ids?.length ? row.message_ids : [row.id]),
      }}
      empty={
        <PageEmpty
          framed
          icon={AlarmClock}
          title={todos.length > 0 ? "No snoozed mail" : "Nothing snoozed"}
          body={snoozedEmptyBody()}
          action={<GoToInbox />}
        />
      }
    />
  );
}
