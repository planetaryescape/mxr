import { X } from "lucide-react";

import { cn } from "@/lib/utils";

import type { Hint } from "./api";

export function AnchoredHint({
  hint,
  onDismiss,
  className,
}: {
  hint: Hint;
  onDismiss: () => void;
  className?: string;
}) {
  return (
    <div
      role="status"
      data-testid="hint"
      data-hint={hint.id}
      className={cn(
        "type-body relative mt-1.5 flex max-w-[60ch] items-start gap-2 rounded-md border border-rule bg-ink-overlay py-1.5 pl-3 pr-1.5 text-text-1 animate-in fade-in-0 slide-in-from-top-1 duration-fast",
        className,
      )}
    >
      <span
        aria-hidden
        className="absolute -top-[5px] left-4 size-2 rotate-45 border-l border-t border-rule bg-ink-overlay"
      />
      <p className="min-w-0 flex-1 text-pretty">
        <span className="pointer-coarse:hidden">{hint.text}</span>
        <span className="hidden pointer-coarse:inline">{hint.touch_text ?? hint.text}</span>
      </p>
      <button
        type="button"
        onClick={(event) => {
          event.stopPropagation();
          onDismiss();
        }}
        aria-label="Dismiss hint (Esc)"
        className="-my-0.5 grid size-6 shrink-0 place-items-center rounded-sm text-text-3 hover:text-text-1"
      >
        <X className="size-3.5" aria-hidden />
      </button>
    </div>
  );
}
