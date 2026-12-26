import { X } from "lucide-react";
import { createPortal } from "react-dom";

import { cn } from "@/lib/utils";

import type { Hint } from "./api";

export const HINT_PLACE_ID = "page-hint";

export function PageHint({
  hint,
  onDismiss,
  className,
}: {
  hint: Hint;
  onDismiss: () => void;
  className?: string;
}) {
  const place = document.getElementById(HINT_PLACE_ID);
  const tip = (
    <div
      role="status"
      data-testid="hint"
      data-hint={hint.id}
      onClick={(event) => event.stopPropagation()}
      className={cn(
        "type-body flex w-fit max-w-[72ch] items-start sm:ml-auto gap-2 rounded-md border border-rule bg-ink-overlay py-1.5 pl-3 pr-1.5 text-text-1 animate-in fade-in-0 duration-fast",
        className,
      )}
    >
      <p className="min-w-0 flex-1 text-pretty">
        <span className="pointer-coarse:hidden">{hint.text}</span>
        <span className="hidden pointer-coarse:inline">{hint.touch_text ?? hint.text}</span>
      </p>
      <button
        type="button"
        onClick={onDismiss}
        aria-label="Dismiss hint (Esc)"
        className="-my-0.5 grid size-6 shrink-0 pointer-coarse:-my-1.5 pointer-coarse:-mr-1.5 pointer-coarse:size-11 place-items-center rounded-sm text-text-3 hover:text-text-1"
      >
        <X className="size-3.5" aria-hidden />
      </button>
    </div>
  );
  return place ? createPortal(tip, place) : tip;
}
