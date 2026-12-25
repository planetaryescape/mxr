import {
  BookOpenText,
  FileText,
  Highlighter,
  MailX,
  MoreHorizontal,
  Shuffle,
  type LucideIcon,
} from "lucide-react";

import { ICON_ONLY, TOOL_BUTTON_CLASS } from "@/components/ToolButton";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuShortcut,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { shownShortcut } from "@/lib/actions/definition";
import { formatChord } from "@/lib/keys/chord";
import { cn } from "@/lib/utils";
import { useKeymapVersion } from "@/state/keymapStore";

interface ReaderChoice {
  id: string;
  label: string;
  icon: LucideIcon;
  run: () => void;
  phoneOnly?: boolean;
}

export function ReaderMore({
  original,
  sentTo,
  onHighlight,
  onOriginal,
  onMarginalia,
  onMove,
  onUnsubscribe,
}: {
  original: boolean;
  sentTo: boolean;
  onHighlight: () => void;
  onOriginal: () => void;
  onMarginalia: () => void;
  onMove: () => void;
  onUnsubscribe: () => void;
}) {
  useKeymapVersion();
  const choices: ReaderChoice[] = [
    {
      id: "reading.reader-highlight",
      label: "Highlight the paragraph at the top",
      icon: Highlighter,
      run: onHighlight,
      phoneOnly: true,
    },
    {
      id: "reading.reader-original",
      label: original ? "Show the cleaned layout" : "Show the sender's layout",
      icon: FileText,
      run: onOriginal,
    },
    {
      id: "reading.reader-marginalia",
      label: sentTo ? "Open in Marginalia" : "Send to Marginalia",
      icon: BookOpenText,
      run: onMarginalia,
    },
    { id: "modes.move", label: "Move to another mode…", icon: Shuffle, run: onMove },
    {
      id: "reading.reader-unsubscribe",
      label: "Unsubscribe…",
      icon: MailX,
      run: onUnsubscribe,
      phoneOnly: true,
    },
  ];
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
      <DropdownMenuContent align="end" className="w-64">
        {choices.map((choice) => {
          const keys = shownShortcut(choice.id);
          return (
            <DropdownMenuItem
              key={choice.id}
              onSelect={choice.run}
              className={choice.phoneOnly ? "sm:hidden" : undefined}
            >
              <choice.icon className="size-3.5" />
              {choice.label}
              {keys ? (
                <DropdownMenuShortcut className="pointer-coarse:hidden">
                  {formatChord(keys)}
                </DropdownMenuShortcut>
              ) : null}
            </DropdownMenuItem>
          );
        })}
      </DropdownMenuContent>
    </DropdownMenu>
  );
}
