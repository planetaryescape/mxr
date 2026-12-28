import { KeyChip } from "@/components/KeyChip";
import { shownShortcut } from "@/lib/actions/definition";
import { formatChord } from "@/lib/keys/chord";
import { useKeymapVersion } from "@/state/keymapStore";

export function ActionKey({
  id,
  className,
  decorative = false,
}: {
  id: string;
  className?: string;
  decorative?: boolean;
}) {
  useKeymapVersion();
  const keys = shownShortcut(id);
  return keys ? (
    <KeyChip className={className} decorative={decorative}>
      {formatChord(keys)}
    </KeyChip>
  ) : null;
}
