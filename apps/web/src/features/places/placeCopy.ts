import type { MailKind, SenderKind, SweepPreview } from "./api";
import { plural } from "@/lib/format";
import { optionLetter } from "@/lib/keys/overlayKeys";

export const KIND_LABELS: Record<SenderKind, string> = {
  people: "People",
  reading: "Reading",
  paper_trail: "Updates",
  screened_out: "Screened out",
};

export interface KindOption {
  kind: SenderKind | null;
  label: string;
  key: string;
  hint: string;
}

export const kindOptions = (): readonly KindOption[] => [
  {
    kind: "people",
    label: "People",
    key: optionLetter("sender-kind-picker.people"),
    hint: "On the desk, like anyone you write to",
  },
  {
    kind: "reading",
    label: "Reading",
    key: optionLetter("sender-kind-picker.reading"),
    hint: "Newsletters and lists, read as a feed",
  },
  {
    kind: "paper_trail",
    label: KIND_LABELS.paper_trail,
    key: optionLetter("sender-kind-picker.paper-trail"),
    hint: "Automated mail, grouped in a digest",
  },
  {
    kind: "screened_out",
    label: "Screened out",
    key: optionLetter("sender-kind-picker.screened-out"),
    hint: "Off the desk and every place",
  },
  {
    kind: null,
    label: "Automatic",
    key: optionLetter("sender-kind-picker.automatic"),
    hint: "Let the rules decide again",
  },
];

export function kindOptionForKey(key: string): KindOption | undefined {
  const options = kindOptions().filter((option) => option.key !== "");
  return (
    options.find((option) => option.key === key) ??
    options.find((option) => option.key.toLowerCase() === key.toLowerCase())
  );
}

export function whyHere(kind: Pick<MailKind, "reason">): string {
  return `Here because: ${kind.reason}.`;
}

export function sweepTitle(preview: SweepPreview, senderLabel: string): string {
  if (preview.count === 0) return `Nothing to sweep from ${senderLabel}`;
  return `Archive ${plural(preview.count, "message")} from ${senderLabel}?`;
}

export function sweepNote(preview: SweepPreview): string {
  const stays =
    preview.pinned_excluded > 0
      ? `${plural(preview.pinned_excluded, "pinned message")} ${preview.pinned_excluded === 1 ? "stays" : "stay"}. `
      : "";
  return `${stays}The sweep archives only the mail in this preview. You can undo for about a minute.`;
}

export function correctionMessage(sender: string, kind: SenderKind | null): string {
  return kind ? `Moved ${sender} to ${KIND_LABELS[kind]}` : `${sender} is automatic again`;
}
