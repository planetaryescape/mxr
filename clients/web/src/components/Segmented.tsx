import { cn } from "@/lib/utils";
import { KeyChip } from "@/components/KeyChip";
import { choiceIndex } from "@/lib/keys/choiceNavigation";

export function Segmented({
  label,
  value,
  options,
  onChange,
  className,
  keys,
}: {
  label: string;
  value: string;
  options: readonly (readonly [id: string, text: string])[];
  onChange: (value: string) => void;
  className?: string;
  keys?: Readonly<Record<string, string | undefined>>;
}) {
  return (
    <div
      role="radiogroup"
      aria-label={label}
      className={cn("inline-flex gap-0.5 rounded-md bg-muted p-0.5", className)}
    >
      {options.map(([id, text]) => (
        <button
          key={id}
          type="button"
          role="radio"
          aria-keyshortcuts={keys?.[id]}
          aria-checked={value === id}
          tabIndex={value === id ? 0 : -1}
          onClick={() => onChange(id)}
          onKeyDown={(event) => {
            if (event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return;
            const at = options.findIndex(([option]) => option === id);
            const index = choiceIndex(event.key, at, options.length);
            if (index === null) return;
            event.preventDefault();
            const next = options[index];
            if (!next) return;
            onChange(next[0]);
            const group = event.currentTarget.parentElement;
            group?.querySelectorAll<HTMLElement>('[role="radio"]')[options.indexOf(next)]?.focus();
          }}
          className={cn(
            "type-body h-7 whitespace-nowrap rounded-sm px-2.5 outline-none focus-visible:ring-2 focus-visible:ring-signal",
            value === id
              ? "bg-background font-medium text-text-1 dark:bg-border"
              : "text-text-2 hover:text-text-1",
          )}
        >
          {text}
          {keys?.[id] ? (
            <KeyChip decorative className="ml-1.5 h-4 px-1">
              {keys[id]}
            </KeyChip>
          ) : null}
        </button>
      ))}
    </div>
  );
}
