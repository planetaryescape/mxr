import { Link } from "@tanstack/react-router";

import { Chip } from "@/components/Chip";
import { KeyChip } from "@/components/KeyChip";
import { cn } from "@/lib/utils";

import { otherModes, type ModeKind, type ThreadModes } from "./membership";
import { RAIL_PATHS } from "./rail";

function PlaceName({ text, short }: { text: string; short: boolean }) {
  const [place = text, ...rest] = text.split(": ");
  if (!short || rest.length === 0) return <span className="min-w-0 truncate">{text}</span>;
  return (
    <span className="min-w-0 truncate">
      {place}
      <span className="max-sm:sr-only @max-3xl:sr-only">: {rest.join(": ")}</span>
    </span>
  );
}

export function AlsoInLine({
  modes,
  here,
  className,
  keys = true,
  links = true,
  chips = false,
  inline = false,
}: {
  modes: ThreadModes | null | undefined;
  here: ModeKind | null;
  className?: string;
  keys?: boolean;
  links?: boolean;
  chips?: boolean;
  inline?: boolean;
}) {
  const others = otherModes(modes, here);
  if (others.length === 0) return null;
  const Container = inline ? "span" : "p";
  return (
    <Container
      data-testid="also-in"
      className={cn(
        inline
          ? "inline-flex min-w-0 max-w-full flex-nowrap items-center gap-x-2 text-2xs text-muted-foreground"
          : "flex flex-wrap gap-x-3 gap-y-0.5 text-xs text-muted-foreground",
        className,
      )}
    >
      {others.map((entry) => (
        <span key={entry.mode} className="inline-flex min-w-0 items-center gap-1">
          {chips && links ? (
            <Chip asChild>
              <Link to={RAIL_PATHS[entry.mode] ?? "/now"} title={entry.reason}>
                {entry.also_in}
              </Link>
            </Chip>
          ) : links ? (
            <Link
              to={RAIL_PATHS[entry.mode] ?? "/now"}
              title={entry.reason}
              className={cn(
                "flex min-w-0 items-center underline decoration-border-strong hover:text-foreground hover:decoration-foreground",
                inline ? "h-5 underline-offset-2" : "min-h-6 underline-offset-4",
              )}
            >
              <PlaceName text={entry.also_in} short={inline} />
            </Link>
          ) : (
            <span title={entry.reason} className="min-w-0 truncate">
              {entry.also_in}
            </span>
          )}
          {keys ? <KeyChip className="h-4 shrink-0 px-1">{entry.key}</KeyChip> : null}
        </span>
      ))}
    </Container>
  );
}
