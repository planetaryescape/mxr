import {
  Archive,
  Clock,
  MailCheck,
  MailOpen,
  Mail,
  ShieldAlert,
  Star,
  Tag,
  Trash2,
  X,
} from "lucide-react";
import type { ComponentType } from "react";

import { rowKey } from "./rowKey";
import type { MessageRowView } from "./types";
import { KeyChip } from "@/components/KeyChip";
import { Button } from "@/components/ui/button";
import { Tip } from "@/components/Tip";
import { createMailVerbs, type MailVerbHooks } from "@/features/mail-actions/mailVerbs";
import type { MailTarget } from "@/features/mail-actions/target";
import { notePointerCommand } from "@/lib/actions/keyHints";
import { withKey } from "@/lib/actions/definition";
import { plural } from "@/lib/format";
import { useSelection } from "@/state/selectionStore";
import { useKeymapVersion } from "@/state/keymapStore";

interface BulkButton {
  command: string;
  label: string;
  action: string;
  Icon: ComponentType<{ className?: string }>;
  danger?: boolean;
}

const BUTTONS: BulkButton[] = [
  { command: "archive", label: "Archive", action: "mail.archive", Icon: Archive },
  { command: "readArchive", label: "Read + archive", action: "mail.read-archive", Icon: MailCheck },
  { command: "markRead", label: "Read", action: "mail.mark-read", Icon: MailOpen },
  { command: "markUnread", label: "Unread", action: "mail.mark-unread", Icon: Mail },
  { command: "toggleStar", label: "Star", action: "mail.star", Icon: Star },
  { command: "label", label: "Label", action: "mail.label", Icon: Tag },
  { command: "snooze", label: "Not now", action: "mail.snooze", Icon: Clock },
  { command: "spam", label: "Spam", action: "mail.spam", Icon: ShieldAlert, danger: true },
  { command: "trash", label: "Trash", action: "mail.trash", Icon: Trash2, danger: true },
];

export function BulkActionBar({
  rows,
  getTarget,
  intercept,
}: {
  rows: MessageRowView[];
  getTarget: () => MailTarget | null;
  intercept?: MailVerbHooks["intercept"];
}) {
  useKeymapVersion();
  const ids = useSelection((s) => s.ids);
  const clear = useSelection((s) => s.clear);
  const selectMany = useSelection((s) => s.selectMany);
  if (ids.size === 0) return null;
  const verbs = createMailVerbs({ getTarget, composeSurface: "overlay", intercept });
  const selected = rows.filter((row) => ids.has(rowKey(row)));
  const messageCount = selected.reduce((total, row) => total + (row.message_ids?.length ?? 1), 0);

  return (
    <div
      role="toolbar"
      aria-label="Selected conversations"
      className="absolute inset-x-3 bottom-3 z-10 flex flex-wrap items-center gap-1 rounded-none border border-border-strong bg-popover p-1.5 shadow-xl"
    >
      <span className="px-2 text-sm">
        <span className="font-semibold">{plural(selected.length, "conversation")}</span>
        {messageCount > selected.length ? (
          <span className="ml-1 text-muted-foreground">({plural(messageCount, "message")})</span>
        ) : null}
      </span>
      {selected.length < rows.length ? (
        <Button variant="ghost" size="xs" onClick={() => selectMany(rows.map(rowKey))}>
          Select all {rows.length}
        </Button>
      ) : null}
      <span className="mx-1 h-5 w-px bg-border" aria-hidden />
      {BUTTONS.map((button, idx) => (
        <span key={button.command} className="inline-flex items-center">
          {button.danger && !BUTTONS[idx - 1]?.danger ? (
            <span className="mx-1 h-5 w-px bg-border" aria-hidden />
          ) : null}
          <Tip label={withKey(button.label, button.action)}>
            <Button
              variant="ghost"
              size="sm"
              className={
                button.danger
                  ? "h-8 gap-1.5 px-2 text-sm text-danger hover:text-danger"
                  : "h-8 gap-1.5 px-2 text-sm"
              }
              aria-label={button.label}
              onClick={() => {
                verbs[button.command]?.();
                notePointerCommand("list", button.command);
              }}
            >
              <button.Icon className="size-3.5" />
              <span className="hidden @3xl:inline">{button.label}</span>
            </Button>
          </Tip>
        </span>
      ))}
      <Button
        variant="ghost"
        size="sm"
        aria-label="Clear selection"
        className="ml-auto h-8 gap-1.5 px-2"
        onClick={clear}
      >
        <X aria-hidden className="size-3.5" />
        <KeyChip aria-hidden>Esc</KeyChip>
      </Button>
    </div>
  );
}
