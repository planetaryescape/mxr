import type { LucideIcon } from "lucide-react";

import { cn } from "@/lib/utils";

export interface ChoiceTile<Id extends string> {
  id: Id;
  label: string;
  description: string;
  Icon: LucideIcon;
}

export function ChoiceTiles<Id extends string>({
  label,
  tiles,
  value,
  onChange,
  className,
}: {
  label: string;
  tiles: readonly ChoiceTile<Id>[];
  value: Id;
  onChange: (id: Id) => void;
  className: string;
}) {
  return (
    <div role="radiogroup" aria-label={label} className={cn("grid gap-2", className)}>
      {tiles.map((tile, index) => (
        <button
          key={tile.id}
          type="button"
          role="radio"
          aria-checked={value === tile.id}
          tabIndex={value === tile.id ? 0 : -1}
          className={cn(
            "rounded-md border p-3 text-left outline-none focus-visible:ring-2 focus-visible:ring-ring",
            value === tile.id
              ? "border-primary bg-primary-muted"
              : "border-border hover:bg-muted/40",
          )}
          onClick={() => onChange(tile.id)}
          onKeyDown={(event) => {
            const count = tiles.length;
            const next = {
              ArrowRight: (index + 1) % count,
              ArrowDown: (index + 1) % count,
              ArrowLeft: (index - 1 + count) % count,
              ArrowUp: (index - 1 + count) % count,
              Home: 0,
              End: count - 1,
            }[event.key];
            if (next === undefined) return;
            event.preventDefault();
            onChange(tiles[next]!.id);
            const radios =
              event.currentTarget.parentElement?.querySelectorAll<HTMLButtonElement>(
                "[role='radio']",
              );
            radios?.[next]?.focus();
          }}
        >
          <tile.Icon className="mb-2 size-4 text-primary" />
          <div className="text-sm font-medium">{tile.label}</div>
          <div className="mt-0.5 text-2xs text-muted-foreground">{tile.description}</div>
        </button>
      ))}
    </div>
  );
}
