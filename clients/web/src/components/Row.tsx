import type { LucideIcon } from "lucide-react";
import { memo, type ComponentPropsWithoutRef, type ReactNode, type Ref } from "react";

import { AccountMark } from "@/components/AccountMark";
import { KeyChip } from "@/components/KeyChip";
import { rowPrimaryTone } from "@/components/rowTone";
import { useRowAccountMark } from "@/features/accounts/useAccountIdentities";
import { safeWebUrl } from "@/lib/safeUrl";
import { cn } from "@/lib/utils";
import { useLanded } from "@/state/landingStore";

export type LampVia = "key" | "pointer";

export interface RowProps extends Omit<ComponentPropsWithoutRef<"li">, "children"> {
  ref?: Ref<HTMLLIElement>;
  lit: boolean;
  via?: LampVia;
  unread?: boolean;
  unreadLabel?: string;
  leaving?: boolean;
  land?: readonly (string | null | undefined)[];
  lead?: ReactNode;
  leadControl?: boolean;
  primary: ReactNode;
  secondary?: ReactNode;
  secondaryDesktopOnly?: boolean;
  wrap?: boolean | "phone";
  trail?: ReactNode;
  time?: ReactNode;
  verbs?: ReactNode;
  verbsOnTouch?: boolean;
  verbsKeepPlace?: boolean;
  renderMain?: (content: ReactNode, className: string) => ReactNode;
  hint?: ReactNode;
  accountId?: string | null;
}

const NO_IDS: readonly string[] = [];

const MAIN = "relative flex min-w-0 flex-1 items-center gap-3 text-left outline-none";

const WRAP_TEXT = {
  never: "truncate",
  always: "line-clamp-2 [overflow-wrap:anywhere]",
  phone: "truncate max-sm:whitespace-normal max-sm:line-clamp-2 max-sm:[overflow-wrap:anywhere]",
} as const;

const WRAP_ROW = {
  never: "h-(--row-height)",
  always: "min-h-(--row-height) py-1.5",
  phone: "h-(--row-height) max-sm:h-auto max-sm:min-h-(--row-height) max-sm:py-1.5",
} as const;

const VERBS_OVER =
  "pointer-fine:absolute pointer-fine:inset-y-0 pointer-fine:right-full pointer-fine:pr-1.5 pointer-fine:pl-6 pointer-fine:[mask-image:linear-gradient(to_right,transparent,black_1.25rem)]";

export const Row = memo(function Row({
  lit,
  via = "key",
  unread,
  unreadLabel = "Unread",
  leaving = false,
  land = NO_IDS,
  lead,
  leadControl = false,
  primary,
  secondary,
  secondaryDesktopOnly = false,
  wrap = false,
  trail,
  time,
  verbs,
  verbsOnTouch = true,
  verbsKeepPlace = false,
  renderMain,
  hint,
  accountId,
  className,
  ref,
  ...rest
}: RowProps) {
  const landed = useLanded(...land);
  const identity = useRowAccountMark(accountId);
  const primaryTone = rowPrimaryTone(unread);
  const wrapping = wrap === "phone" ? "phone" : wrap ? "always" : "never";
  const over = wrapping === "always";
  const secondaryTone = unread ? "text-text-1" : "text-text-2";
  const text = (
    <>
      {/* The inbox spells "Unread" into its own aria-label; elsewhere the
          state is typographic, so give assistive tech the same fact without
          changing the visible text. */}
      {unread ? <span className="sr-only">{unreadLabel}. </span> : null}
      {leadControl ? null : lead}
      <span className="min-w-0 flex-1">
        <span className={cn("type-body block", WRAP_TEXT[wrapping], primaryTone)}>{primary}</span>
        {secondary ? (
          <span
            className={cn(
              "type-body block",
              wrap === "phone" ? WRAP_TEXT.phone : "truncate",
              secondaryTone,
              secondaryDesktopOnly && "hidden sm:block",
            )}
          >
            {secondary}
          </span>
        ) : null}
      </span>
    </>
  );
  return (
    <li
      {...rest}
      ref={ref}
      data-lit={lit ? "true" : undefined}
      data-unread={unread ? "true" : undefined}
      data-leaving={leaving ? "true" : undefined}
      className={cn(
        "group/row relative mx-2",
        leaving && "row-fold pointer-events-none",
        landed && "landed",
        className,
      )}
    >
      <div className={cn("relative isolate flex items-center gap-3 px-3", WRAP_ROW[wrapping])}>
        <span
          aria-hidden
          className={cn(
            "absolute inset-0 -z-10 rounded-lg bg-selection opacity-0",
            lit && "opacity-100",
            via === "pointer" && "transition-[opacity] duration-fast",
          )}
        />
        {leadControl ? lead : null}
        {renderMain ? renderMain(text, MAIN) : <div className={MAIN}>{text}</div>}
        {trail || verbs || time || identity ? (
          <div
            className={cn(
              "type-meta flex max-sm:max-w-[60%] shrink-0 items-center text-text-3",
              over && "relative self-stretch",
            )}
          >
            {trail ? (
              <div
                className={cn(
                  "flex min-w-0 items-center gap-2.5 max-sm:overflow-hidden",
                  verbs &&
                    !over &&
                    "pointer-fine:group-hover/row:hidden group-focus-within/row:hidden",
                  verbs && lit && "pointer-coarse:hidden",
                  verbs && verbsKeepPlace && "max-sm:pointer-coarse:flex!",
                  verbs && !verbsOnTouch && "pointer-coarse:@max-xl/list:flex!",
                )}
              >
                {trail}
              </div>
            ) : null}
            {identity ? <AccountMark identity={identity} className="ml-2.5" /> : null}
            {verbs ? (
              <div
                className={cn(
                  "min-w-0 items-center gap-1 text-text-2 max-sm:overflow-hidden",
                  over && VERBS_OVER,
                  wrapping === "phone" && "max-sm:-my-0.5",
                  over && "pointer-coarse:-my-0.5",
                  over && (lit ? "bg-selection" : "bg-background"),
                  "hidden pointer-fine:group-hover/row:flex group-focus-within/row:flex",
                  lit && "pointer-coarse:flex",
                  verbsKeepPlace && "max-sm:pointer-coarse:flex max-sm:pointer-coarse:-ml-2",
                  verbsKeepPlace && !lit && "max-sm:pointer-coarse:invisible",
                  !verbsOnTouch && "pointer-coarse:@max-xl/list:hidden!",
                )}
              >
                {verbs}
              </div>
            ) : null}
            {time ? (
              <div
                className={cn(
                  "flex shrink-0 items-center whitespace-nowrap tabular-nums",
                  identity ? "ml-1.5" : "ml-2.5",
                )}
              >
                {time}
              </div>
            ) : null}
          </div>
        ) : null}
      </div>
      {hint}
    </li>
  );
});

const NAME_FROM = {
  sm: { name: "hidden sm:inline", icon: "sm:hidden", keyBesideIcon: "max-sm:hidden" },
  list: {
    name: "hidden @3xl/list:inline",
    icon: "@3xl/list:hidden",
    keyBesideIcon: "@max-3xl/list:hidden",
  },
  "list-or-touch": {
    name: "hidden pointer-coarse:inline @3xl/list:inline",
    icon: "pointer-coarse:hidden @3xl/list:hidden",
    keyBesideIcon: "@max-3xl/list:hidden",
  },
} as const;

export function RowVerb({
  keys,
  label,
  onClick,
  href,
  testId,
  ariaLabel,
  className,
  Icon,
  plain = false,
  title,
  nameFrom = "sm",
  short,
}: {
  keys?: string;
  label: string;
  short?: string;
  Icon?: LucideIcon;
  onClick?: () => void;
  href?: string;
  testId?: string;
  ariaLabel?: string;
  className?: string;
  plain?: boolean;
  title?: string;
  nameFrom?: "sm" | "list" | "list-or-touch";
}) {
  const classes = cn(
    "inline-flex h-7 items-center gap-1.5 whitespace-nowrap rounded-md px-1.5 hover:bg-subtle hover:text-text-1 focus-visible:text-text-1 pointer-coarse:h-11 pointer-coarse:min-w-11 pointer-coarse:justify-center",
    Icon && "max-sm:min-w-9 max-sm:justify-center",
    className,
  );
  const shows = NAME_FROM[nameFrom];
  const content = (
    <>
      {keys ? (
        <KeyChip
          decorative
          className={cn("h-4 px-1 pointer-coarse:hidden", Icon && shows.keyBesideIcon)}
        >
          {keys}
        </KeyChip>
      ) : null}
      {Icon ? <Icon aria-hidden className={cn("size-4", shows.icon)} /> : null}
      <span className={shows.name}>{label}</span>
      {Icon || nameFrom !== "sm" ? null : (
        <span className="sm:hidden">{short ?? label.split(" ")[0]}</span>
      )}
    </>
  );
  if (plain) {
    return (
      <span
        aria-hidden
        title={title ?? `${label} (${keys})`}
        onClick={(event) => {
          event.stopPropagation();
          onClick?.();
        }}
        className={cn(classes, "cursor-pointer")}
      >
        {content}
      </span>
    );
  }
  if (href) {
    const safeHref = safeWebUrl(href);
    if (!safeHref) return null;
    return (
      <a
        href={safeHref}
        target="_blank"
        rel="noreferrer noopener"
        data-testid={testId}
        aria-label={ariaLabel ?? label}
        onClick={(event) => event.stopPropagation()}
        className={classes}
      >
        {content}
      </a>
    );
  }
  return (
    <button
      type="button"
      data-testid={testId}
      aria-label={ariaLabel ?? label}
      onClick={(event) => {
        event.stopPropagation();
        onClick?.();
      }}
      className={classes}
    >
      {content}
    </button>
  );
}
