import { MoreHorizontal, type LucideIcon } from "lucide-react";
import { createContext, useContext, type ReactNode } from "react";

import { ModeFrame, type FrameWidth } from "@/components/ModeFrame";
import { ParentLink, type ParentPage } from "@/components/ParentLink";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { cn } from "@/lib/utils";
import { usePublishPageTitle } from "@/state/pageTitleStore";
import { choiceIndex } from "@/lib/keys/choiceNavigation";
import { KeyChip } from "@/components/KeyChip";

export interface PageAction {
  label: string;
  onSelect: () => void;
  icon?: LucideIcon;
  destructive?: boolean;
  disabled?: boolean;
}

export interface FramePanes {
  split: boolean;
}

export const FramePanesContext = createContext<FramePanes>({ split: false });

export const READER_TOOLBAR_HEIGHT = 44;

export interface PageFrameProps {
  parent?: ParentPage;
  eyebrow?: ReactNode;
  title: string;
  titleContent?: ReactNode;
  purpose?: ReactNode;
  primary?: ReactNode;
  overflow?: readonly PageAction[];
  tabs?: ReactNode;
  tabsShortcut?: string;
  freshness?: ReactNode;
  width?: FrameWidth;
  wrapTitle?: boolean;
  detail?: boolean;
  publishTitle?: boolean;
  className?: string;
  titleTestId?: string;
  titleId?: string;
  purposeTestId?: string;
  as?: "header" | "div";
}

export function PageFrame({
  parent,
  eyebrow,
  title,
  titleContent,
  purpose,
  primary,
  overflow,
  tabs,
  tabsShortcut,
  freshness,
  width = "list",
  wrapTitle = false,
  detail = false,
  publishTitle = true,
  className,
  titleTestId,
  titleId,
  purposeTestId = "mode-header",
  as = "header",
}: PageFrameProps) {
  usePublishPageTitle(publishTitle ? title : null);
  const panes = useContext(FramePanesContext);
  const hasActions = Boolean(primary) || (overflow?.length ?? 0) > 0;
  const Heading = panes.split && detail ? "h2" : "h1";
  const Wrapper = as;
  return (
    <Wrapper
      data-testid="page-frame"
      data-tabs={tabs ? "true" : "false"}
      className="shrink-0 border-b border-rule-soft"
    >
      <ModeFrame
        width={width}
        className={cn("flex flex-col px-5 pt-3", tabs ? "pb-0" : "pb-3", className)}
      >
        {parent ? (
          <div>
            <ParentLink {...parent} />
          </div>
        ) : null}
        <div className="flex min-h-8 shrink-0 items-center justify-between gap-4">
          <div className="flex min-w-0 items-baseline gap-2.5">
            <Heading
              title={title}
              id={titleId}
              data-testid={titleTestId}
              className={cn(
                "type-title min-w-0 text-text-1",
                wrapTitle ? "line-clamp-3 text-balance" : "truncate",
              )}
            >
              {titleContent ?? title}
            </Heading>
            {eyebrow ? (
              <div className="type-meta flex shrink-0 items-center text-text-3">{eyebrow}</div>
            ) : null}
          </div>
          {hasActions ? (
            <div className="flex shrink-0 items-center gap-2">
              {primary}
              {overflow && overflow.length > 0 ? <PageOverflow actions={overflow} /> : null}
            </div>
          ) : null}
        </div>
        {purpose || (!tabs && freshness) ? (
          <div className="flex items-baseline justify-between gap-4">
            {purpose ? (
              <p data-testid={purposeTestId} className="type-body line-clamp-2 min-w-0 text-text-2">
                {purpose}
              </p>
            ) : null}
            {!tabs && freshness ? (
              <div
                className={cn(
                  "type-meta min-w-0 overflow-hidden text-text-3",
                  purpose && "max-w-[65%] shrink-0",
                )}
              >
                {freshness}
              </div>
            ) : null}
          </div>
        ) : null}
        {tabs ? (
          <div className="mt-2 flex h-8 pointer-coarse:h-11 shrink-0 items-end justify-between gap-4">
            <div
              className="min-w-0 flex-1 overflow-x-auto [scrollbar-width:none]"
              data-choice-controls
              onKeyDown={(event) => {
                if (
                  event.defaultPrevented ||
                  event.altKey ||
                  event.ctrlKey ||
                  event.metaKey ||
                  event.shiftKey
                )
                  return;
                if (!(event.target instanceof Element)) return;
                const current = event.target.closest<HTMLAnchorElement>("a[href]");
                if (!current) return;
                const links = [
                  ...event.currentTarget.querySelectorAll<HTMLAnchorElement>("a[href]"),
                ];
                const next = choiceIndex(event.key, links.indexOf(current), links.length);
                if (next === null) return;
                event.preventDefault();
                links[next]?.focus();
              }}
            >
              {tabs}
            </div>
            {tabsShortcut ? (
              <span className="shrink-0 pb-1">
                <KeyChip>{tabsShortcut}</KeyChip>
              </span>
            ) : null}
            {freshness ? (
              <div className="type-meta hidden shrink-0 pb-2 text-text-3 sm:block">{freshness}</div>
            ) : null}
          </div>
        ) : null}
      </ModeFrame>
    </Wrapper>
  );
}

function PageOverflow({ actions }: { actions: readonly PageAction[] }) {
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <Button
          type="button"
          variant="ghost"
          size="icon-sm"
          aria-label="More actions"
          className="-mr-2 text-text-2"
        >
          <MoreHorizontal className="size-4" />
        </Button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end">
        {actions.map((action) => (
          <DropdownMenuItem
            key={action.label}
            disabled={action.disabled}
            onSelect={action.onSelect}
            className={cn(action.destructive && "text-danger focus:text-danger")}
          >
            {action.icon ? <action.icon className="size-4" /> : null}
            {action.label}
          </DropdownMenuItem>
        ))}
      </DropdownMenuContent>
    </DropdownMenu>
  );
}
