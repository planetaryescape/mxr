import {
  Archive,
  Check,
  Clock,
  Mail,
  MailCheck,
  MailOpen,
  Minus,
  MoreHorizontal,
  ShieldAlert,
  Star,
  Tag,
  Trash2,
  X,
  type LucideIcon,
} from "lucide-react";

import { rowKey } from "./rowKey";
import type { MessageRowView } from "./types";
import { ActionKey } from "@/components/ActionKey";
import { ModeFrame } from "@/components/ModeFrame";
import { Tip } from "@/components/Tip";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { createMailVerbs, type MailVerbHooks } from "@/features/mail-actions/mailVerbs";
import type { MailTarget } from "@/features/mail-actions/target";
import { withKey } from "@/lib/actions/definition";
import { notePointerCommand } from "@/lib/actions/keyHints";
import { cn } from "@/lib/utils";
import { useKeymapVersion } from "@/state/keymapStore";
import { useSelection } from "@/state/selectionStore";

interface BulkButton {
  command: string;
  label: string;
  short?: string;
  action: string;
  Icon: LucideIcon;
  danger?: boolean;
}

const FIRST: BulkButton[] = [
  { command: "archive", label: "Archive", action: "mail.archive", Icon: Archive },
  {
    command: "markRead",
    label: "Mark as read",
    short: "Read",
    action: "mail.mark-read",
    Icon: MailOpen,
  },
  {
    command: "readArchive",
    label: "Read and archive",
    short: "Read, archive",
    action: "mail.read-archive",
    Icon: MailCheck,
  },
  { command: "trash", label: "Trash", action: "mail.trash", Icon: Trash2, danger: true },
];

const MORE: BulkButton[] = [
  { command: "markUnread", label: "Mark as unread", action: "mail.mark-unread", Icon: Mail },
  { command: "toggleStar", label: "Star", action: "mail.star", Icon: Star },
  { command: "label", label: "Label", action: "mail.label", Icon: Tag },
  { command: "snooze", label: "Snooze", action: "mail.snooze", Icon: Clock },
  { command: "spam", label: "Mark as spam", action: "mail.spam", Icon: ShieldAlert, danger: true },
];

export function BulkActionBar({
  rows,
  getTarget,
  intercept,
  hasMore,
  gathering,
  filtering,
  selectAllLabel = "Select all",
  onSelectAll,
  onClear,
}: {
  rows: MessageRowView[];
  getTarget: () => MailTarget | null;
  intercept?: MailVerbHooks["intercept"];
  hasMore: boolean;
  gathering: boolean;
  filtering: boolean;
  selectAllLabel?: string;
  onSelectAll: () => void;
  onClear: () => void;
}) {
  useKeymapVersion();
  const ids = useSelection((s) => s.ids);
  const count = rows.reduce((total, row) => total + (ids.has(rowKey(row)) ? 1 : 0), 0);

  const allLabel = filtering ? "Select all shown" : selectAllLabel;

  if (count === 0 && !gathering) {
    return (
      <Bar>
        <button
          type="button"
          onClick={onSelectAll}
          className="type-meta group/all -ml-1 flex h-7 items-center gap-3 rounded-md pl-1 pr-2 text-text-2 outline-none hover:text-text-1 focus-visible:ring-2 focus-visible:ring-signal pointer-coarse:h-11"
        >
          <TickBox />
          {allLabel}
          <ActionKey id="list.select-all-chord" />
        </button>
      </Bar>
    );
  }

  const every = count === rows.length && !hasMore;
  const verbs = createMailVerbs({ getTarget, composeSurface: () => "overlay", intercept });
  const run = (command: string) => {
    verbs[command]?.();
    if (count === 1) notePointerCommand("list", command);
  };

  return (
    <Bar label="Selected mail">
      <button
        type="button"
        role="checkbox"
        aria-checked={every ? true : "mixed"}
        aria-label={allLabel}
        disabled={gathering}
        onClick={every ? onClear : onSelectAll}
        className="-ml-1 grid size-7 shrink-0 place-items-start rounded-md outline-none focus-visible:ring-2 focus-visible:ring-signal pointer-coarse:size-11"
      >
        <span className="grid size-full place-items-center">
          <TickBox state={every ? "all" : "some"} />
        </span>
      </button>
      <span role="status" className="type-body shrink-0 pr-1 tabular-nums text-text-1">
        {gathering
          ? `Selecting… ${count.toLocaleString()}`
          : every && count > 1
            ? `All ${count.toLocaleString()} ${filtering ? "shown " : ""}selected`
            : `${count.toLocaleString()} selected`}
      </span>
      {gathering ? null : (
        <>
          {every ? null : (
            <Button variant="link" size="sm" className="shrink-0 px-1.5" onClick={onSelectAll}>
              {allLabel}
            </Button>
          )}
          <div className="flex shrink-0 items-center gap-1 max-sm:order-2 max-sm:w-full max-sm:justify-between">
            {FIRST.map(({ command, label, short, action, Icon, danger }) => (
              <Tip key={command} label={withKey(label, action)}>
                <Button
                  variant="ghost"
                  size="sm"
                  aria-label={label}
                  className={cn(
                    "shrink-0 gap-1.5 px-2 max-sm:h-11 max-sm:flex-col max-sm:gap-0.5",
                    danger && "text-danger hover:text-danger",
                  )}
                  onClick={() => run(command)}
                >
                  <Icon className="size-4" aria-hidden />
                  <span className="hidden @3xl:inline">{label}</span>
                  <span className="type-meta sm:hidden">{short ?? label}</span>
                </Button>
              </Tip>
            ))}
            <DropdownMenu>
              <DropdownMenuTrigger asChild>
                <Button
                  variant="ghost"
                  size="sm"
                  aria-label="More for the selected mail"
                  className="shrink-0 px-2"
                >
                  <MoreHorizontal className="size-4" aria-hidden />
                </Button>
              </DropdownMenuTrigger>
              <DropdownMenuContent align="end">
                {MORE.map(({ command, label, action, Icon, danger }) => (
                  <DropdownMenuItem
                    key={command}
                    onSelect={() => run(command)}
                    className={cn(danger && "text-danger focus:text-danger")}
                  >
                    <Icon className="size-4" aria-hidden />
                    {label}
                    <ActionKey id={action} className="ml-auto" />
                  </DropdownMenuItem>
                ))}
              </DropdownMenuContent>
            </DropdownMenu>
          </div>
        </>
      )}
      <Tip label={gathering ? "Stop (Esc)" : "Clear selection (Esc)"}>
        <Button
          variant="ghost"
          size="sm"
          aria-label={gathering ? "Stop selecting" : "Clear selection"}
          className="ml-auto shrink-0 px-2 max-sm:order-1"
          onClick={onClear}
        >
          <X aria-hidden className="size-4" />
        </Button>
      </Tip>
    </Bar>
  );
}

function Bar({ label, children }: { label?: string; children: React.ReactNode }) {
  return (
    <div className="shrink-0 border-b border-rule-soft">
      <ModeFrame
        role={label ? "toolbar" : undefined}
        aria-label={label}
        className="flex min-h-10 items-center gap-1 pl-7 pr-3 max-sm:flex-wrap pointer-coarse:min-h-12"
      >
        {children}
      </ModeFrame>
    </div>
  );
}

function TickBox({ state }: { state?: "all" | "some" }) {
  return (
    <span
      aria-hidden
      className={cn(
        "grid size-4 shrink-0 place-items-center rounded-sm border",
        state
          ? "border-primary bg-primary text-primary-foreground"
          : "border-text-3 group-hover/all:border-text-1",
      )}
    >
      {state === "all" ? <Check className="size-3" strokeWidth={3} /> : null}
      {state === "some" ? <Minus className="size-3" strokeWidth={3} /> : null}
    </span>
  );
}
