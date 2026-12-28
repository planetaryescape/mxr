import {
  Archive,
  BellRing,
  Check,
  ChevronDown,
  Clock,
  Loader2,
  MoreHorizontal,
  Paperclip,
  Send,
  Trash2,
} from "lucide-react";
import { useRef } from "react";

import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
  DropdownMenuShortcut,
  DropdownMenuSub,
  DropdownMenuSubContent,
  DropdownMenuSubTrigger,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { describeChoice } from "@/features/time/api";
import { useResolvedPresets } from "@/features/time/useNaturalTime";
import { cn } from "@/lib/utils";
import type { ComposeEditor } from "@/state/uiPrefsStore";

import { OTHER_TEXT_SAVED } from "./session/composeDraft";
import { formatComposeShortcut } from "./session/composeShortcuts";

const REMIND_PRESETS = [
  { label: "1 day", input: "in 1 day" },
  { label: "3 days", input: "in 3 days" },
  { label: "1 week", input: "in 7 days" },
] as const;

interface ComposeActionBarProps {
  onSend: () => void;
  onSendLater: () => void;
  onSendAndArchive?: () => void;
  onSendAndRemind: (at: Date, label: string) => void;
  onSendAndRemindCustom: () => void;
  onAttach: () => void;
  uploading: number;
  busy: boolean;
  locked?: boolean;
  saveStatus: string;
  dirty: boolean;
  saveError: string | null;
  onRetrySave: () => void;
  choices?: readonly TextChoice[];
  editorPreference: ComposeEditor;
  onEditorChange: (editor: ComposeEditor) => void;
  onReturnToLetter: () => void;
  onOpenSnippets: () => void;
  onOpenSignatures: () => void;
  onDiscard?: () => void;
}

export interface TextChoice {
  label: string;
  onChoose: () => void;
}

const EDITOR_CHOICES: readonly (readonly [ComposeEditor, string])[] = [
  ["markdown", "Plain text"],
  ["tiptap", "Rich text"],
  ["codemirror-vim", "Vim keys"],
];

export function ComposeActionBar({
  onSend,
  onSendLater,
  onSendAndArchive,
  onSendAndRemind,
  onSendAndRemindCustom,
  onAttach,
  uploading,
  busy,
  locked = busy,
  saveStatus,
  dirty,
  saveError,
  onRetrySave,
  choices,
  editorPreference,
  onEditorChange,
  onReturnToLetter,
  onOpenSnippets,
  onOpenSignatures,
  onDiscard,
}: ComposeActionBarProps) {
  const choseEditor = useRef(false);
  const escapedSendMenu = useRef(false);
  const escapedWritingMenu = useRef(false);
  return (
    <footer className="shrink-0 border-t border-rule">
      {choices ? (
        <div className="border-b border-rule">
          <div
            role="alert"
            className="mx-auto flex w-full max-w-[860px] flex-wrap items-center gap-x-3 gap-y-2 px-3 py-2.5 sm:px-5"
          >
            <span className="min-w-0 flex-[1_1_16rem] text-xs text-text-1">
              <span className="font-medium text-destructive">Not saved. </span>
              {saveError ?? OTHER_TEXT_SAVED}
            </span>
            <span className="flex shrink-0 gap-2">
              {choices.map(({ label, onChoose }) => (
                <Button
                  key={label}
                  type="button"
                  variant="outline"
                  size="sm"
                  onClick={onChoose}
                  disabled={busy}
                >
                  {label}
                </Button>
              ))}
            </span>
          </div>
        </div>
      ) : null}
      <div className="mx-auto flex min-h-14 w-full max-w-[860px] flex-wrap items-center gap-x-1 gap-y-1 sm:gap-x-2 px-3 py-2 sm:px-5">
        <Button
          type="button"
          onClick={onSend}
          disabled={busy}
          className="gap-2 pointer-coarse:h-11"
        >
          <Send className="size-4" />
          Send
          <kbd className="ml-0.5 rounded-sm max-sm:hidden border border-primary-foreground/25 bg-primary-foreground/10 px-1 py-0.5 text-xs tabular-nums leading-none">
            {formatComposeShortcut("Mod+Enter")}
          </kbd>
        </Button>
        <DropdownMenu>
          <DropdownMenuTrigger asChild>
            <Button
              type="button"
              variant="ghost"
              size="icon-sm"
              disabled={busy}
              aria-label="More send options"
            >
              <ChevronDown className="size-3.5" />
            </Button>
          </DropdownMenuTrigger>
          <DropdownMenuContent
            align="start"
            className="w-72"
            onEscapeKeyDown={() => {
              escapedSendMenu.current = true;
            }}
            onCloseAutoFocus={(event) => {
              if (!escapedSendMenu.current) return;
              escapedSendMenu.current = false;
              event.preventDefault();
              onReturnToLetter();
            }}
          >
            <DropdownMenuItem onSelect={() => onSendLater()}>
              <Clock className="size-3.5" />
              Send later…
              <DropdownMenuShortcut className="pointer-coarse:hidden">
                {formatComposeShortcut("Mod+Shift+l")}
              </DropdownMenuShortcut>
            </DropdownMenuItem>
            {onSendAndArchive ? (
              <DropdownMenuItem onSelect={() => onSendAndArchive()}>
                <Archive className="size-3.5" />
                Send and archive
                <DropdownMenuShortcut className="pointer-coarse:hidden">
                  {formatComposeShortcut("Mod+Shift+Enter")}
                </DropdownMenuShortcut>
              </DropdownMenuItem>
            ) : null}
            <DropdownMenuSub>
              <DropdownMenuSubTrigger>
                <BellRing className="size-3.5" />
                Send and remind me if no reply in
              </DropdownMenuSubTrigger>
              <DropdownMenuSubContent>
                <RemindPresetItems onSendAndRemind={onSendAndRemind} />
                <DropdownMenuItem onSelect={() => onSendAndRemindCustom()}>
                  Custom…
                </DropdownMenuItem>
              </DropdownMenuSubContent>
            </DropdownMenuSub>
          </DropdownMenuContent>
        </DropdownMenu>
        <Button
          type="button"
          variant="ghost"
          size="sm"
          onClick={onAttach}
          disabled={uploading > 0}
          className="gap-1.5"
        >
          {uploading > 0 ? (
            <Loader2 className="size-3.5 animate-spin" />
          ) : (
            <Paperclip className="size-3.5" />
          )}
          <span className="max-sm:sr-only">Attach</span>
        </Button>
        <DropdownMenu>
          <DropdownMenuTrigger asChild>
            <Button type="button" variant="ghost" size="icon-sm" aria-label="Writing options">
              <MoreHorizontal className="size-4" />
            </Button>
          </DropdownMenuTrigger>
          <DropdownMenuContent
            align="start"
            className="w-52"
            onEscapeKeyDown={() => {
              escapedWritingMenu.current = true;
            }}
            onCloseAutoFocus={(event) => {
              if (!choseEditor.current && !escapedWritingMenu.current) return;
              choseEditor.current = false;
              escapedWritingMenu.current = false;
              event.preventDefault();
              onReturnToLetter();
            }}
          >
            <DropdownMenuLabel>Editor</DropdownMenuLabel>
            {EDITOR_CHOICES.map(([editor, name]) => (
              <DropdownMenuItem
                key={editor}
                onSelect={() => {
                  choseEditor.current = true;
                  onEditorChange(editor);
                }}
              >
                {name}
                {editorPreference === editor ? <Check className="ml-auto size-3.5" /> : null}
              </DropdownMenuItem>
            ))}
            <DropdownMenuSeparator />
            <DropdownMenuItem onSelect={onOpenSnippets}>Insert snippet…</DropdownMenuItem>
            <DropdownMenuItem onSelect={onOpenSignatures}>Insert signature…</DropdownMenuItem>
            {onDiscard ? (
              <>
                <DropdownMenuSeparator />
                <DropdownMenuItem
                  disabled={locked}
                  onSelect={onDiscard}
                  className="text-destructive focus:text-destructive"
                >
                  <Trash2 className="size-3.5" />
                  Discard draft
                </DropdownMenuItem>
              </>
            ) : null}
          </DropdownMenuContent>
        </DropdownMenu>
        <div className="ml-auto flex min-w-0 max-w-full items-center gap-3">
          {choices ? null : saveError ? (
            <span role="alert" className="flex min-w-0 items-center gap-1.5">
              <span
                className="line-clamp-2 min-w-0 text-xs font-medium text-destructive"
                title={saveError}
              >
                Not saved: {saveError}
              </span>
              <Button
                type="button"
                variant="outline"
                size="sm"
                onClick={onRetrySave}
                disabled={busy}
                className="h-6 shrink-0 px-2 text-2xs"
              >
                Retry
              </Button>
            </span>
          ) : (
            <span
              className={cn(
                "whitespace-nowrap text-2xs",
                dirty ? "text-text-1" : "text-muted-foreground",
              )}
            >
              {saveStatus}
            </span>
          )}
        </div>
      </div>
    </footer>
  );
}

function RemindPresetItems({
  onSendAndRemind,
}: {
  onSendAndRemind: (at: Date, label: string) => void;
}) {
  const times = useResolvedPresets(REMIND_PRESETS);
  return REMIND_PRESETS.map((preset, index) => {
    const { choice = null, failed = false } = times[index] ?? {};
    return (
      <DropdownMenuItem
        key={preset.input}
        disabled={!choice}
        onSelect={() => {
          if (choice) onSendAndRemind(new Date(choice.at), describeChoice(choice));
        }}
      >
        {preset.label}
        <DropdownMenuShortcut className="tabular-nums tracking-normal">
          {choice ? describeChoice(choice) : failed ? "Unavailable" : "…"}
        </DropdownMenuShortcut>
      </DropdownMenuItem>
    );
  });
}
