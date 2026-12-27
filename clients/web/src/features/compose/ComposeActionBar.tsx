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
  saveStatus: string;
  dirty: boolean;
  saveError: string | null;
  onRetrySave: () => void;
  editorPreference: ComposeEditor;
  onEditorChange: (editor: ComposeEditor) => void;
  onReturnToLetter: () => void;
  onOpenSnippets: () => void;
  onOpenSignatures: () => void;
}

export function ComposeActionBar({
  onSend,
  onSendLater,
  onSendAndArchive,
  onSendAndRemind,
  onSendAndRemindCustom,
  onAttach,
  uploading,
  busy,
  saveStatus,
  dirty,
  saveError,
  onRetrySave,
  editorPreference,
  onEditorChange,
  onReturnToLetter,
  onOpenSnippets,
  onOpenSignatures,
}: ComposeActionBarProps) {
  const choseEditor = useRef(false);
  const chooseEditor = (editor: ComposeEditor) => {
    choseEditor.current = true;
    onEditorChange(editor);
  };
  return (
    <footer className="shrink-0 border-t border-rule">
      <div className="mx-auto flex min-h-14 w-full max-w-[860px] flex-wrap items-center gap-x-1 gap-y-1 sm:gap-x-2 px-3 py-2 sm:px-5">
        <Button type="button" onClick={onSend} disabled={busy} className="gap-2">
          <Send className="size-4" />
          Send
          <kbd className="ml-0.5 rounded-sm max-sm:hidden border border-primary-foreground/25 bg-primary-foreground/10 px-1 py-0.5 font-mono text-2xs leading-none">
            ⌘↵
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
          <DropdownMenuContent align="start" className="w-64">
            <DropdownMenuItem onSelect={() => onSendLater()}>
              <Clock className="size-3.5" />
              Send later…
              <DropdownMenuShortcut>⇧⌘L</DropdownMenuShortcut>
            </DropdownMenuItem>
            {onSendAndArchive ? (
              <DropdownMenuItem onSelect={() => onSendAndArchive()}>
                <Archive className="size-3.5" />
                Send and archive
                <DropdownMenuShortcut>⇧⌘↵</DropdownMenuShortcut>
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
            onCloseAutoFocus={(event) => {
              if (!choseEditor.current) return;
              choseEditor.current = false;
              event.preventDefault();
              onReturnToLetter();
            }}
          >
            <DropdownMenuLabel>Editor</DropdownMenuLabel>
            <DropdownMenuItem onSelect={() => chooseEditor("tiptap")}>
              {editorPreference === "tiptap" ? <Check className="size-3.5" /> : null}
              Rich text
            </DropdownMenuItem>
            <DropdownMenuItem onSelect={() => chooseEditor("codemirror-vim")}>
              {editorPreference === "codemirror-vim" ? <Check className="size-3.5" /> : null}
              Markdown
            </DropdownMenuItem>
            <DropdownMenuSeparator />
            <DropdownMenuItem onSelect={onOpenSnippets}>Insert snippet…</DropdownMenuItem>
            <DropdownMenuItem onSelect={onOpenSignatures}>Insert signature…</DropdownMenuItem>
          </DropdownMenuContent>
        </DropdownMenu>
        <div className="ml-auto flex min-w-0 shrink-0 items-center gap-3">
          {saveError ? (
            <span role="alert" className="flex min-w-0 items-center gap-1.5">
              <span className="truncate text-2xs font-medium text-destructive" title={saveError}>
                Not saved: {saveError}
              </span>
              <Button
                type="button"
                variant="outline"
                size="sm"
                onClick={onRetrySave}
                disabled={busy}
                className="h-6 px-2 text-2xs"
              >
                Retry
              </Button>
            </span>
          ) : (
            <span
              className={cn(
                "whitespace-nowrap text-2xs",
                dirty ? "text-warning" : "text-muted-foreground",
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
        <DropdownMenuShortcut className="font-mono tracking-normal tabular-nums">
          {choice ? describeChoice(choice) : failed ? "Unavailable" : "…"}
        </DropdownMenuShortcut>
      </DropdownMenuItem>
    );
  });
}
