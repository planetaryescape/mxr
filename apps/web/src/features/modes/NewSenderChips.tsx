import { Ban, Bell, MessagesSquare, Newspaper, type LucideIcon } from "lucide-react";
import { Tip } from "@/components/Tip";

import { correctSender } from "@/features/places/senderKind";
import type { SenderKind } from "@/features/places/api";
import { shownShortcut } from "@/lib/actions/definition";
import { cn } from "@/lib/utils";
import { useKeymapVersion } from "@/state/keymapStore";

import type { ScreenerQuestion } from "./membership";
import { optionLetter } from "@/lib/keys/overlayKeys";

interface SenderAnswer {
  kind: SenderKind;
  key: string;
  label: string;
  Glyph: LucideIcon;
}

export const newSenderAnswers = (): readonly SenderAnswer[] => [
  {
    kind: "people",
    key: optionLetter("new-sender-picker.people"),
    label: "Messages",
    Glyph: MessagesSquare,
  },
  {
    kind: "paper_trail",
    key: optionLetter("new-sender-picker.paper-trail"),
    label: "Notices",
    Glyph: Bell,
  },
  {
    kind: "reading",
    key: optionLetter("new-sender-picker.reading"),
    label: "Newsletters",
    Glyph: Newspaper,
  },
  {
    kind: "screened_out",
    key: optionLetter("new-sender-picker.screened-out"),
    label: "Block",
    Glyph: Ban,
  },
];

export function newSenderNote(): string | null {
  const moveKey = shownShortcut("modes.move");
  if (!moveKey) return null;
  return `New sender: ${moveKey} then ${newSenderAnswers()
    .map((c) => `${c.key} ${c.label}`)
    .join(" · ")}`;
}

export function answerNewSender(
  question: ScreenerQuestion,
  label: string,
  kind: SenderKind,
): Promise<boolean> {
  return correctSender(
    { accountId: question.account_id, senderEmail: question.sender_email, label },
    kind,
  );
}

export function NewSenderChips({
  question,
  label,
  className,
}: {
  question: ScreenerQuestion;
  label: string;
  className?: string;
}) {
  useKeymapVersion();
  const moveKey = shownShortcut("modes.move");
  return (
    <div
      data-testid="new-sender-question"
      role="group"
      aria-label={question.question}
      className={cn("flex items-center gap-1.5", className)}
    >
      {newSenderAnswers().map(({ kind, key, label: name, Glyph }) => (
        <Tip key={kind} label={moveKey ? `${name} (${moveKey} then ${key})` : name}>
          <button
            type="button"
            aria-label={name}
            onClick={(event) => {
              event.stopPropagation();
              void answerNewSender(question, label, kind);
            }}
            className="inline-flex h-6 items-center gap-1 rounded-md border border-rule px-1.5 text-text-2 hover:border-text-3 hover:text-text-1 focus-visible:border-signal"
          >
            <Glyph aria-hidden className="size-3.5" strokeWidth={1.75} />
          </button>
        </Tip>
      ))}
    </div>
  );
}
