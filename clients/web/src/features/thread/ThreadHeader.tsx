import {
  Archive,
  ArrowRightCircle,
  ChevronDown,
  ChevronUp,
  Clock,
  CornerDownRight,
  Download,
  Eye,
  FileText,
  Forward,
  Link as LinkIcon,
  Mail,
  MailX,
  Maximize2,
  Minimize2,
  MoreHorizontal,
  Paperclip,
  PenLine,
  Reply,
  ReplyAll,
  ShieldAlert,
  Shuffle,
  Star,
  Tag,
  TextQuote,
  Trash2,
  UserRound,
  UserSearch,
  Users,
  X,
  type LucideIcon,
} from "lucide-react";

import type { ReactNode } from "react";

import { PageFrame } from "@/components/PageFrame";
import { Segmented } from "@/components/Segmented";
import { shownShortcut } from "@/lib/actions/definition";
import {
  ICON_ONLY,
  ReaderToolbar,
  TOOL_BUTTON_CLASS,
  ToolbarRule,
  ToolButton,
} from "@/components/ToolButton";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuSeparator,
  DropdownMenuShortcut,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import type { MessageLabelView, ThreadResponse } from "@/features/mailbox/types";
import { ReaderModesLine } from "@/features/modes/ReaderModesLine";
import { runPointerCommand } from "@/lib/actions/keyHints";
import { formatChord } from "@/lib/keys/chord";
import { plural } from "@/lib/format";
import { cn } from "@/lib/utils";
import type { ReaderView } from "@/state/uiPrefsStore";

import { LabelBadge } from "./LabelBadge";
import { useKeymapVersion } from "@/state/keymapStore";

const run = (command: string) => () => runPointerCommand("reader", command);

interface ThreadHeaderProps {
  data: ThreadResponse;
  labels: MessageLabelView[];
  leftInbox: boolean;
  starred: boolean;
  canReplyAll: boolean;
  hasAttachments: boolean;
  view: ReaderView;
  full: boolean;
  position: { index: number; total: number; more: boolean } | null;
  contextChip?: ReactNode;
}

export function ThreadHeader({
  data,
  labels,
  leftInbox,
  starred,
  canReplyAll,
  hasAttachments,
  view,
  full,
  position,
  contextChip,
}: ThreadHeaderProps) {
  useKeymapVersion();
  const people = data.thread.participants.map((person) => person.name?.trim() || person.email);
  const showPeople = people.length > 2;
  const canGo = {
    back: position !== null && position.index > 0,
    on: position !== null && (position.index < position.total - 1 || position.more),
  };
  return (
    <header className="shrink-0 bg-background">
      <ReaderToolbar>
        <IconAction icon={X} label="Close" keys={shownShortcut("reader.close")} command="close" />
        <span className="contents max-sm:hidden">
          <IconAction
            icon={ChevronUp}
            label="Previous conversation"
            keys={shownShortcut("reader.prev-thread")}
            command="prevThread"
            disabled={!canGo.back}
          />
          <IconAction
            icon={ChevronDown}
            label="Next conversation"
            keys={shownShortcut("reader.next-thread")}
            command="nextThread"
            disabled={!canGo.on}
          />
          {position ? (
            <span className="type-meta ml-1 hidden whitespace-nowrap text-text-3 @md:inline">
              {position.index + 1} of {position.total}
              {position.more ? "+" : ""}
              <span className="sr-only">
                {" "}
                {position.total === 1 && !position.more ? "conversation" : "conversations"}
              </span>
            </span>
          ) : null}
        </span>
        <ToolbarRule />
        {/*
          Persistent controls, each earning its place: Close, previous and
          next move through the queue (used on every thread); Archive is the
          most frequent verb; Snooze is deferral, a first-class verb; the
          view switch shows which view is on. Everything else lives in More,
          with its key, and in the command palette. Reply sits at the end of
          the thread (ReplyField), where reading ends.
        */}
        <IconAction
          icon={Archive}
          label="Archive"
          keys={shownShortcut("mail.archive")}
          command="archive"
        />
        <IconAction
          icon={Clock}
          label="Snooze"
          keys={shownShortcut("mail.snooze")}
          command="snooze"
        />
        <span className="ml-auto flex shrink-0 items-center gap-1.5 pointer-coarse:gap-0">
          {contextChip}
          <ViewSwitch view={view} />
          <MoreMenu
            hasAttachments={hasAttachments}
            canReplyAll={canReplyAll}
            starred={starred}
            full={full}
            view={view}
            canGo={canGo}
          />
        </span>
      </ReaderToolbar>
      <PageFrame
        as="div"
        width="reader"
        wrapTitle
        detail
        publishTitle={false}
        purposeTestId="thread-people"
        eyebrow={plural(data.thread.message_count, "message")}
        title={data.thread.subject || "(no subject)"}
        purpose={
          showPeople
            ? `${people.slice(0, 4).join(", ")}${people.length > 4 ? ` and ${people.length - 4} more` : ""}`
            : undefined
        }
        freshness={
          <span className="flex min-w-0 max-w-full flex-wrap items-center gap-x-2 gap-y-1">
            <ReaderModesLine threadId={data.thread.id} inline />
            <span role="status">{leftInbox ? "No longer in the inbox" : null}</span>
            {labels.length > 0 ? (
              <span className="flex min-w-0 flex-wrap items-center gap-1">
                {labels.map((label) => (
                  <LabelBadge key={label.id} label={label} />
                ))}
              </span>
            ) : null}
          </span>
        }
      />
    </header>
  );
}

function IconAction({
  icon,
  label,
  keys,
  command,
  disabled,
}: {
  icon: LucideIcon;
  label: string;
  keys?: string;
  command: string;
  disabled?: boolean;
}) {
  return (
    <ToolButton
      iconOnly
      icon={icon}
      label={label}
      keys={keys}
      disabled={disabled}
      onClick={run(command)}
    />
  );
}

const VIEWS: { id: ReaderView; label: string; command: string }[] = [
  { id: "formatted", label: "Formatted", command: "viewHtml" },
  { id: "reader", label: "Reader", command: "viewReader" },
  { id: "plain", label: "Plain", command: "viewPlain" },
];

function ViewSwitch({ view }: { view: ReaderView }) {
  useKeymapVersion();
  const keys = {
    formatted: shownShortcut("reader.view-html"),
    reader: shownShortcut("reader.view-reader"),
    plain: shownShortcut(view === "reader" ? "reader.view-reader" : "reader.view-html"),
    [view]: undefined,
  };
  const choose = (id: string) => {
    const option = VIEWS.find((candidate) => candidate.id === id);
    if (option && view !== option.id) runPointerCommand("reader", option.command);
  };
  const current = VIEWS.find((option) => option.id === view)?.label;
  return (
    <>
      <Segmented
        label="Message view"
        value={view}
        options={VIEWS.map((option) => [option.id, option.label])}
        keys={keys}
        onChange={choose}
        className="mr-1 hidden sm:@2xl:inline-flex"
      />
      <DropdownMenu>
        <DropdownMenuTrigger asChild>
          <Button
            variant="ghost"
            size="sm"
            aria-label={`Message view: ${current}`}
            className={cn(TOOL_BUTTON_CLASS, "max-sm:hidden @2xl:hidden")}
          >
            {current}
            <ChevronDown aria-hidden className="size-3.5" />
          </Button>
        </DropdownMenuTrigger>
        <DropdownMenuContent align="end">
          <DropdownMenuRadioGroup value={view} onValueChange={choose}>
            {VIEWS.map((option) => (
              <DropdownMenuRadioItem key={option.id} value={option.id}>
                {option.label}
                {keys[option.id] ? (
                  <DropdownMenuShortcut className="pointer-coarse:hidden">
                    {formatChord(keys[option.id]!)}
                  </DropdownMenuShortcut>
                ) : null}
              </DropdownMenuRadioItem>
            ))}
          </DropdownMenuRadioGroup>
        </DropdownMenuContent>
      </DropdownMenu>
    </>
  );
}

interface MoreItem {
  label: string;
  command: string;
  action?: string;
  icon: LucideIcon;
  divider?: boolean;
  danger?: boolean;
  phoneOnly?: boolean;
  disabled?: boolean;
}

interface CanGo {
  back: boolean;
  on: boolean;
}

function phoneItems(view: ReaderView, canGo: CanGo): MoreItem[] {
  const others = VIEWS.filter((option) => option.id !== view);
  return [
    {
      label: "Previous conversation",
      command: "prevThread",
      icon: ChevronUp,
      phoneOnly: true,
      disabled: !canGo.back,
    },
    {
      label: "Next conversation",
      command: "nextThread",
      icon: ChevronDown,
      phoneOnly: true,
      disabled: !canGo.on,
      divider: true,
    },
    ...others.map((option, index) => ({
      label: `Show as ${option.label.toLowerCase()}`,
      command: option.command,
      icon: Eye,
      phoneOnly: true,
      divider: index === others.length - 1,
    })),
  ];
}

function moreItems(state: {
  starred: boolean;
  full: boolean;
  view: ReaderView;
  canGo: CanGo;
}): MoreItem[] {
  return [
    { label: "Reply", command: "reply", action: "mail.reply", icon: Reply },
    {
      label: "Reply all",
      command: "replyAll",
      action: "mail.reply-all",
      icon: ReplyAll,
    },
    {
      label: "Forward",
      command: "forward",
      action: "mail.forward",
      icon: Forward,
      divider: true,
    },
    ...phoneItems(state.view, state.canGo),
    {
      label: "Move to…",
      command: "moveToMode",
      action: "modes.move",
      icon: Shuffle,
    },
    {
      label: "Move sender…",
      command: "moveSender",
      action: "modes.move-sender",
      icon: Users,
      divider: true,
    },
    {
      label: state.starred ? "Unstar" : "Star",
      command: "toggleStar",
      action: "mail.star",
      icon: Star,
    },
    { label: "Labels…", command: "label", action: "mail.label", icon: Tag },
    {
      label: "Mark unread",
      command: "markUnread",
      action: "mail.mark-unread",
      icon: Mail,
    },
    {
      label: "Mark read and archive",
      command: "readArchive",
      action: "mail.read-archive",
      icon: Archive,
    },
    {
      label: "Move to label…",
      command: "move",
      action: "mail.move",
      icon: ArrowRightCircle,
    },
    {
      label: "Reply later at a time…",
      command: "replyLater",
      icon: CornerDownRight,
      divider: true,
    },
    {
      label: "Move to Trash",
      command: "trash",
      action: "mail.trash",
      icon: Trash2,
      danger: true,
      divider: true,
    },
    {
      label: "Mark as spam",
      command: "spam",
      action: "mail.spam",
      icon: ShieldAlert,
      danger: true,
    },
    {
      label: "Unsubscribe…",
      command: "unsubscribe",
      action: "mail.unsubscribe",
      icon: MailX,
      divider: true,
    },
    { label: "Summarize", command: "summarize", icon: TextQuote },
    {
      label: "Thread briefing",
      command: "briefing",
      action: "mail.briefing",
      icon: FileText,
    },
    { label: "Who is this sender?", command: "whois", icon: UserSearch },
    {
      label: "Sender profile",
      command: "senderProfile",
      action: "mail.sender-profile",
      icon: UserRound,
    },
    {
      label: "Draft a reply",
      command: "draftAssist",
      icon: PenLine,
      divider: true,
    },
    {
      label: state.full ? "Show the list" : "Full width",
      command: "fullscreen",
      action: "reader.fullscreen",
      icon: state.full ? Minimize2 : Maximize2,
    },
    { label: "Links", command: "links", action: "mail.links", icon: LinkIcon },
    {
      label: "Attachments",
      command: "attachments",
      action: "mail.attachments",
      icon: Paperclip,
    },
    {
      label: "Export as Markdown",
      command: "exportThread",
      action: "mail.export",
      icon: Download,
    },
    {
      label: "Raw headers",
      command: "headers",
      action: "reader.headers",
      icon: FileText,
    },
    {
      label: "Open original in a new tab",
      command: "openOriginal",
      action: "reader.open-original",
      icon: Maximize2,
    },
  ];
}

function MoreMenu({
  hasAttachments,
  canReplyAll,
  starred,
  full,
  view,
  canGo,
}: {
  hasAttachments: boolean;
  canReplyAll: boolean;
  starred: boolean;
  full: boolean;
  view: ReaderView;
  canGo: CanGo;
}) {
  useKeymapVersion();
  const items = moreItems({ starred, full, view, canGo }).filter(
    (item) =>
      (item.command !== "attachments" || hasAttachments) &&
      (item.command !== "replyAll" || canReplyAll),
  );
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <Button
          variant="ghost"
          size="sm"
          aria-label="More actions"
          className={cn(TOOL_BUTTON_CLASS, ICON_ONLY)}
        >
          <MoreHorizontal aria-hidden className="size-4" strokeWidth={1.75} />
        </Button>
      </DropdownMenuTrigger>
      <DropdownMenuContent
        align="end"
        data-phone-sheet=""
        className="max-h-[70vh] w-64 overflow-y-auto"
      >
        {items.map((item) => {
          const keys = item.action ? shownShortcut(item.action) : undefined;
          return (
            <div key={item.command} className={item.phoneOnly ? "sm:hidden" : undefined}>
              <DropdownMenuItem
                onSelect={run(item.command)}
                disabled={item.disabled}
                className={item.danger ? "text-danger focus:text-danger" : undefined}
              >
                <item.icon className="size-3.5" />
                {item.label}
                {keys ? (
                  <DropdownMenuShortcut className="pointer-coarse:hidden">
                    {formatChord(keys)}
                  </DropdownMenuShortcut>
                ) : null}
              </DropdownMenuItem>
              {item.divider ? <DropdownMenuSeparator /> : null}
            </div>
          );
        })}
      </DropdownMenuContent>
    </DropdownMenu>
  );
}
