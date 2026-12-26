import type { UndoNotice } from "@/features/mail-actions/undoNotice";
import type { ModeDoneOutcome } from "@/features/modes/modeDone";

import { cachedHint } from "./api";
import { dismissHint } from "./useHint";

const DONE_HERE = "done_here";

type DoneMessage = (done: readonly ModeDoneOutcome[]) => UndoNotice;

export function withDoneHereHint(message: DoneMessage): DoneMessage {
  const hint = cachedHint(DONE_HERE);
  if (!hint || hint.seen) return message;
  const text =
    hint.touch_text && window.matchMedia("(pointer: coarse)").matches ? hint.touch_text : hint.text;
  return (done) => {
    dismissHint(DONE_HERE);
    const { title, detail } = message(done);
    return { title, detail: [detail, text].filter(Boolean).join(" ") };
  };
}
