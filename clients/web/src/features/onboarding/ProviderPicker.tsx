import { cn } from "@/lib/utils";

import { PROVIDER_TILES, type Provider } from "./providers";

export function ProviderPicker({
  provider,
  onChange,
}: {
  provider: Provider;
  onChange: (provider: Provider) => void;
}) {
  return (
    <div role="radiogroup" aria-label="Provider" className="grid gap-2 sm:grid-cols-3">
      {PROVIDER_TILES.map((tile, index) => (
        <button
          key={tile.id}
          type="button"
          role="radio"
          aria-checked={provider === tile.id}
          tabIndex={provider === tile.id ? 0 : -1}
          className={cn(
            "rounded-md border p-3 text-left outline-none focus-visible:ring-2 focus-visible:ring-ring",
            provider === tile.id
              ? "border-primary bg-primary-muted"
              : "border-border hover:bg-muted/40",
          )}
          onClick={() => onChange(tile.id)}
          onKeyDown={(event) => {
            const count = PROVIDER_TILES.length;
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
            onChange(PROVIDER_TILES[next]!.id);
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
