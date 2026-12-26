import { toast } from "sonner";

import { shownShortcut } from "@/lib/actions/definition";
import { formatChord } from "@/lib/keys/chord";

export const LETTER_ACTIONS = {
  single: "mail.reply",
  all: "mail.reply-all",
  forward: "mail.forward",
} as const;

export function sayNoLetter(mode: keyof typeof LETTER_ACTIONS): void {
  const key = shownShortcut(LETTER_ACTIONS[mode]);
  toast.info(`You can't ${mode === "forward" ? "forward" : "reply"} from here`, {
    id: "no-letter",
    description: key ? `Open an email, then press ${formatChord(key)}.` : "Open an email first.",
  });
}
