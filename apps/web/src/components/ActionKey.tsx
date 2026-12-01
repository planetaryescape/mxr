import { KeyChip } from "@/components/KeyChip";
import { shownShortcut } from "@/lib/actions/definition";
import { formatChord } from "@/lib/keys/chord";

export function ActionKey({ id, className }: { id: string; className?: string }) {
  const keys = shownShortcut(id);
  return keys ? <KeyChip className={className}>{formatChord(keys)}</KeyChip> : null;
}
