import { Link, useNavigate, useRouterState } from "@tanstack/react-router";
import {
  Bookmark,
  ChevronRight,
  ChevronsLeft,
  ChevronsRight,
  Ellipsis,
  FolderOpen,
  PenSquare,
  Search,
  Settings,
  Shield,
} from "lucide-react";
import { Fragment, useEffect, useMemo, useRef } from "react";

import { AccountMark } from "@/components/AccountMark";
import { AccountSwitcher } from "@/components/AccountSwitcher";
import { ActionKey } from "@/components/ActionKey";
import { AssistantToggle } from "@/components/AssistantToggle";
import { DemoMark } from "@/components/DemoMark";
import {
  isEntryActive,
  mailEntries,
  toolEntries,
  viewEntries,
  type NavEntry,
  type NavSection,
} from "@/components/navMap";
import { railNavEntries } from "@/components/sidebarRail";
import { UnreadDot } from "@/components/UnreadDot";
import { ThemePicker } from "@/components/ThemePicker";
import { Button } from "@/components/ui/button";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { useSettling } from "@/features/modes/settling";
import { useRowAccountMark } from "@/features/accounts/useAccountIdentities";
import { useArchiveResumeSearch } from "@/features/archive/archiveNavigation";
import { newMessageIntent, useComposeUi } from "@/features/compose/composeUiStore";
import { lensesFromShell } from "@/features/mailbox/lenses";
import { useShellQuery } from "@/features/mailbox/useMailboxQuery";
import { ArchiveRecoveryPanel } from "@/features/mail-actions/ArchiveRecoveryPanel";
import { useRailQuery, type Rail } from "@/features/modes/rail";
import { labelColor } from "@/features/thread/LabelBadge";
import { useShortcutScope } from "@/hooks/useShortcutScope";
import { shownShortcut, withKey } from "@/lib/actions/definition";
import { plural } from "@/lib/format";
import { formatChord } from "@/lib/keys/chord";
import { useScopeController } from "@/lib/keys/controllers";
import { cn } from "@/lib/utils";
import { useMailboxPane } from "@/state/mailboxPaneStore";
import { useModals } from "@/state/modalStore";
import { useKeymapVersion } from "@/state/keymapStore";
import { useUiPrefs } from "@/state/uiPrefsStore";

export function screenerEntry(rail: Rail, accountScope: string | null): NavEntry | null {
  const waiting = rail.more.find((link) => link.id === "screener");
  const count = waiting?.count ?? 0;
  if (count <= 0) return null;
  return {
    key: "screener",
    to: "/screener",
    search: { account: waiting?.account_id ?? undefined },
    label: "Screener",
    Icon: Shield,
    count,
    hint: accountScope
      ? undefined
      : `${plural(count, "new sender")} in the first account with any; pick an account to see its own`,
    shortcut: shownShortcut("nav.screener"),
  };
}

type SidebarStop =
  | { kind: "header"; section: NavSection }
  | { kind: "entry"; entry: NavEntry; section: NavSection };

const LIST_SECTIONS = new Set(["places", "saved", "mail", "views", "labels", "categories"]);

export function useNavSections(): NavSection[] {
  const archiveSearch = useArchiveResumeSearch();
  const shell = useShellQuery();
  const accountScope = useUiPrefs((s) => s.accountScope);
  const rail = useRailQuery();
  const keys = useKeymapVersion();
  return useMemo<NavSection[]>(() => {
    const lenses = lensesFromShell(shell.data);
    const labels = lenses.filter((lens) => lens.section === "labels");
    const categories = lenses.filter((lens) => lens.section === "categories");
    const saved = lenses.filter((lens) => lens.section === "saved");
    const places: NavEntry[] = railNavEntries(rail.data).map((entry) => ({
      key: entry.key,
      to: entry.to,
      search: entry.key === "archive" ? archiveSearch : undefined,
      label: entry.label,
      Icon: entry.Icon,
      shortcut: entry.shortcut,
      count: entry.count,
      quietCount: !entry.badge,
      early: entry.early,
      hint: [entry.header, entry.early].filter(Boolean).join(" ") || undefined,
    }));
    const screener = rail.data ? screenerEntry(rail.data, accountScope) : null;
    const views = viewEntries().map((entry) =>
      entry.key === "screener" && screener ? screener : entry,
    );
    const result: NavSection[] = [
      { id: "places", foldable: false, entries: places },
      { id: "mail", title: "Mail", foldable: true, entries: mailEntries() },
      { id: "views", title: "Views", foldable: true, entries: views },
      { id: "tools", title: "Tools", foldable: true, entries: toolEntries() },
    ];
    if (labels.length > 0) {
      result.push({
        id: "labels",
        title: "Labels",
        foldable: true,
        entries: labels.map((lens) => ({
          key: lens.key,
          to: lens.path,
          label: lens.label,
          Icon: FolderOpen,
          color: labelColor(lens.label),
          accountId: lens.accountId,
        })),
      });
    }
    if (saved.length > 0) {
      result.push({
        id: "saved",
        title: "Saved searches",
        foldable: true,
        entries: saved.map((lens, index) => ({
          key: lens.key,
          to: lens.path,
          label: lens.label,
          Icon: Bookmark,
          shortcut: index < 9 ? `g ${index + 1}` : undefined,
        })),
      });
    }
    if (categories.length > 0) {
      result.push({
        id: "categories",
        title: "Categories",
        foldable: true,
        entries: categories.map((lens) => ({
          key: lens.key,
          to: lens.path,
          label: lens.label,
          Icon: FolderOpen,
        })),
      });
    }
    return result;
    // eslint-disable-next-line react-hooks/exhaustive-deps -- the entries read keys, which change when the keymap does
  }, [archiveSearch, accountScope, rail.data, shell.data, keys]);
}

export function Sidebar({
  collapsed,
  canExpand = true,
}: {
  collapsed: boolean;
  canExpand?: boolean;
}) {
  const setCollapsed = useUiPrefs((s) => s.setSidebarCollapsed);
  const userCollapsed = useUiPrefs((s) => s.sidebarCollapsed);
  const folded = useUiPrefs((s) => s.collapsedSections);
  const toggleSection = useUiPrefs((s) => s.toggleSection);
  const setMoreOpen = useModals((s) => s.setMoreSheetOpen);
  const navigate = useNavigate();
  const path = useRouterState({ select: (s) => s.location.pathname });
  const lane = useRouterState({
    select: (s) =>
      "turn" in s.location.search
        ? s.location.search.turn
        : "lane" in s.location.search
          ? s.location.search.lane
          : undefined,
  });
  const activePane = useMailboxPane((s) => s.activePane);
  const setActivePane = useMailboxPane((s) => s.setActivePane);
  const focusIndex = useMailboxPane((s) => s.sidebarIndex);
  const setFocusIndex = useMailboxPane((s) => s.setSidebarIndex);
  const listRef = useRef<HTMLDivElement>(null);

  const allSections = useNavSections();
  const sections = useMemo(
    () => (collapsed ? allSections.filter((section) => section.id === "places") : allSections),
    [allSections, collapsed],
  );

  const visible = useMemo<SidebarStop[]>(
    () =>
      sections.flatMap((section) => {
        const header: SidebarStop[] =
          section.title && section.foldable ? [{ kind: "header", section }] : [];
        if (section.foldable && folded.includes(section.id)) return header;
        return [
          ...header,
          ...section.entries.map((entry) => ({ kind: "entry" as const, entry, section })),
        ];
      }),
    [folded, sections],
  );

  const sidebarFocused = activePane === "sidebar";
  useShortcutScope("sidebar", sidebarFocused);
  const clamp = (index: number) => Math.max(0, Math.min(visible.length - 1, index));
  const visibleCount = visible.length;
  const current = visible[clamp(focusIndex)];
  useScopeController("sidebar", {
    down: () => setFocusIndex(clamp(focusIndex + 1)),
    up: () => setFocusIndex(clamp(focusIndex - 1)),
    top: () => setFocusIndex(0),
    bottom: () => setFocusIndex(visible.length - 1),
    open: () => {
      if (!current) return;
      if (current.kind === "header") {
        toggleSection(current.section.id);
        return;
      }
      void navigate({ to: current.entry.to, search: current.entry.search });
      if (LIST_SECTIONS.has(current.section.id)) setActivePane("mailbox");
    },
    prevSection: () => {
      const at = clamp(focusIndex);
      const previous = visible.findLastIndex((stop, index) => stop.kind === "header" && index < at);
      setFocusIndex(Math.max(0, previous));
    },
    nextSection: () => {
      const at = clamp(focusIndex);
      const next = visible.findIndex((stop, index) => stop.kind === "header" && index > at);
      if (next >= 0) setFocusIndex(next);
    },
  });

  useEffect(() => {
    if (sidebarFocused) return;
    const index = visible.findIndex(
      (stop) => stop.kind === "entry" && isEntryActive(path, lane, stop.entry),
    );
    if (index >= 0 && index !== focusIndex) setFocusIndex(index);
  }, [focusIndex, lane, path, setFocusIndex, sidebarFocused, visible]);

  useEffect(() => {
    if (!sidebarFocused) return;
    const index = Math.max(0, Math.min(visibleCount - 1, focusIndex));
    listRef.current
      ?.querySelector<HTMLElement>(`[data-nav-index="${index}"]`)
      ?.scrollIntoView({ block: "nearest" });
  }, [focusIndex, sidebarFocused, visibleCount]);

  let runningIndex = -1;
  return (
    <div
      className="flex h-full min-h-0 flex-col"
      onMouseDown={(event) => {
        const item = (event.target as Element).closest<HTMLElement>("[data-nav-index]");
        if (item) setFocusIndex(Number(item.dataset.navIndex));
        setActivePane("sidebar");
      }}
    >
      <div className={cn("flex shrink-0 flex-col gap-2 p-2", collapsed && "items-center")}>
        <AccountSwitcher collapsed={collapsed} />
        <SidebarActions collapsed={collapsed} />
        {collapsed ? null : <DemoMark />}
        <ArchiveRecoveryPanel compact={collapsed} />
      </div>

      <div
        ref={listRef}
        tabIndex={-1}
        className="scroll-fade-y min-h-0 flex-1 overflow-y-auto overflow-x-hidden px-2 pb-2 outline-none"
        data-active-pane={sidebarFocused ? "true" : undefined}
      >
        {sections.map((section) => {
          const isFolded = section.foldable && folded.includes(section.id);
          const headerIndex = section.title && section.foldable ? (runningIndex += 1) : -1;
          return (
            <nav
              key={section.id}
              aria-label={section.title ?? "Places"}
              className={cn("flex flex-col gap-px", section.id !== "places" && "mt-4")}
            >
              {section.title ? (
                <button
                  type="button"
                  onClick={() => toggleSection(section.id)}
                  aria-expanded={!isFolded}
                  data-nav-index={headerIndex >= 0 ? headerIndex : undefined}
                  className={cn(
                    "type-eyebrow group mb-0.5 flex w-full items-center gap-1 rounded-md px-2 py-1 text-text-3 hover:text-text-2",
                    sidebarFocused &&
                      headerIndex >= 0 &&
                      clamp(focusIndex) === headerIndex &&
                      "ring-1 ring-inset ring-sidebar-ring",
                  )}
                >
                  <ChevronRight
                    className={cn("size-3 transition-transform", !isFolded && "rotate-90")}
                  />
                  {section.title}
                </button>
              ) : null}
              {isFolded
                ? null
                : section.entries.map((entry) => {
                    runningIndex += 1;
                    const index = runningIndex;
                    const link = (
                      <SidebarLink
                        key={entry.key}
                        entry={entry}
                        index={index}
                        onActivate={() => {
                          setFocusIndex(index);
                          if (LIST_SECTIONS.has(section.id)) setActivePane("mailbox");
                        }}
                        collapsed={collapsed}
                        active={isEntryActive(path, lane, entry)}
                        focused={sidebarFocused && clamp(focusIndex) === index}
                      />
                    );
                    return section.id === "places" &&
                      (entry.key === "messages" || entry.key === "inbox") ? (
                      <Fragment key={entry.key}>
                        <div aria-hidden className="h-3" />
                        {link}
                      </Fragment>
                    ) : (
                      link
                    );
                  })}
            </nav>
          );
        })}
      </div>

      <div
        className={cn(
          "flex shrink-0 gap-0.5 p-2",
          collapsed ? "flex-col items-center" : "items-center",
        )}
      >
        <Tooltip>
          <TooltipTrigger asChild>
            <Button variant="ghost" size="icon-sm" className="text-text-2" asChild>
              <Link to="/settings" aria-label="Settings">
                <Settings className="size-4" />
              </Link>
            </Button>
          </TooltipTrigger>
          <TooltipContent side="right">{withKey("Settings", "nav.settings")}</TooltipContent>
        </Tooltip>
        <ThemePicker />
        <AssistantToggle />
        {collapsed ? (
          <Tooltip>
            <TooltipTrigger asChild>
              <Button
                variant="ghost"
                size="icon-sm"
                onClick={() => setMoreOpen(true)}
                aria-label="More places"
                data-more-trigger
                className="text-text-3"
              >
                <Ellipsis className="size-4" />
              </Button>
            </TooltipTrigger>
            <TooltipContent side="right">Mail, views, tools and labels</TooltipContent>
          </Tooltip>
        ) : null}
        {canExpand ? (
          <Tooltip>
            <TooltipTrigger asChild>
              <Button
                variant="ghost"
                size="icon-sm"
                onClick={() => setCollapsed(!userCollapsed)}
                aria-label={userCollapsed ? "Expand sidebar" : "Collapse sidebar"}
                className={cn("text-text-2", !collapsed && "ml-auto")}
              >
                {userCollapsed ? (
                  <ChevronsRight className="size-4" />
                ) : (
                  <ChevronsLeft className="size-4" />
                )}
              </Button>
            </TooltipTrigger>
            <TooltipContent side="right">
              {userCollapsed ? "Expand sidebar" : "Collapse sidebar"}
            </TooltipContent>
          </Tooltip>
        ) : null}
      </div>
    </div>
  );
}

function SidebarActions({ collapsed }: { collapsed: boolean }) {
  const setSearchOpen = useModals((s) => s.setSearchPaletteOpen);
  const writing = useComposeUi((s) => s.intent !== null);
  const compose = (
    <Tooltip>
      <TooltipTrigger asChild>
        <Button
          variant={writing ? "secondary" : "default"}
          size="icon-sm"
          className="shrink-0"
          onClick={() => useComposeUi.getState().openCompose(newMessageIntent(), "overlay")}
          aria-label="Compose new email"
        >
          <PenSquare className="size-4" />
        </Button>
      </TooltipTrigger>
      <TooltipContent side={collapsed ? "right" : "bottom"}>
        {withKey("New message", "shell.compose")}
      </TooltipContent>
    </Tooltip>
  );
  if (collapsed) {
    return (
      <>
        <Tooltip>
          <TooltipTrigger asChild>
            <Button
              variant="secondary"
              size="icon-sm"
              onClick={() => setSearchOpen(true)}
              aria-label="Search mail"
            >
              <Search className="size-4" />
            </Button>
          </TooltipTrigger>
          <TooltipContent side="right">{withKey("Search", "shell.search-palette")}</TooltipContent>
        </Tooltip>
        {compose}
      </>
    );
  }
  return (
    <div className="flex items-center gap-1.5">
      <Button
        variant="secondary"
        size="sm"
        className="min-w-0 flex-1 justify-start gap-2 px-2 font-normal text-text-2"
        onClick={() => setSearchOpen(true)}
      >
        <Search aria-hidden="true" className="size-3.5" />
        <span className="min-w-0 flex-1 truncate text-left">
          Search<span className="sr-only"> mail</span>
        </span>
        <ActionKey id="shell.search-palette" decorative />
      </Button>
      {compose}
    </div>
  );
}

export function NavMark({ entry, className }: { entry: NavEntry; className?: string }) {
  if (entry.color) {
    return (
      <span
        aria-hidden
        className={cn("flex size-4 shrink-0 items-center justify-center", className)}
      >
        {/* A validated hex (labelColor), never raw data in a style value. */}
        <span className="size-1.5" style={{ backgroundColor: entry.color }} />
      </span>
    );
  }
  return <entry.Icon className={cn("size-4 shrink-0", className)} />;
}

function SidebarLink({
  entry,
  index,
  collapsed,
  active,
  focused,
  onActivate,
}: {
  entry: NavEntry;
  index: number;
  onActivate: () => void;
  collapsed: boolean;
  active: boolean;
  focused: boolean;
}) {
  const count = entry.count && entry.count > 0 ? entry.count : null;
  const accountMark = useRowAccountMark(entry.accountId);
  const settling = useSettling(entry.key);
  const link = (
    <Link
      to={entry.to}
      search={entry.search}
      activeOptions={{ exact: true }}
      title={entry.hint}
      onClick={onActivate}
      data-nav-index={index}
      aria-current={active ? "page" : undefined}
      aria-label={collapsed ? `${entry.label}${count ? `, ${count}` : ""}` : undefined}
      className={cn(
        "group relative flex h-8 items-center gap-2.5 rounded-md px-2 text-sm",
        collapsed && "mx-auto w-10 justify-center px-0",
        active
          ? "bg-subtle font-medium text-text-1"
          : "text-text-2 hover:bg-subtle/60 hover:text-text-1",
        focused && "ring-1 ring-inset ring-sidebar-ring",
      )}
    >
      <NavMark entry={entry} className={active ? "text-text-1" : "text-text-3"} />
      {!collapsed && accountMark ? <AccountMark identity={accountMark} /> : null}
      {!collapsed ? (
        <span className="min-w-0 flex-1 truncate">
          {entry.label}
          {entry.early ? (
            <span data-testid="rail-early" className="type-meta ml-1.5 text-text-3">
              early
            </span>
          ) : null}
        </span>
      ) : null}
      {!collapsed && entry.shortcut ? (
        <span className="type-meta hidden text-text-3 group-hover:inline">
          {formatChord(entry.shortcut)}
        </span>
      ) : null}
      {!collapsed && count ? (
        <span
          data-testid="rail-count"
          aria-busy={settling["aria-busy"]}
          className={cn(
            "type-meta group-hover:hidden",
            entry.quietCount ? "text-text-3" : "font-semibold text-unread-marker",
            settling.className,
          )}
        >
          {count > 9999 ? "9999+" : count.toLocaleString()}
        </span>
      ) : null}
      {collapsed && count && !entry.quietCount ? (
        <UnreadDot className="absolute right-1.5 top-1.5" />
      ) : null}
    </Link>
  );
  if (!collapsed) return link;
  return (
    <Tooltip>
      <TooltipTrigger asChild>{link}</TooltipTrigger>
      <TooltipContent side="right">
        {entry.label}
        {entry.shortcut ? (
          <span className="ml-2 text-text-3">{formatChord(entry.shortcut)}</span>
        ) : null}
      </TooltipContent>
    </Tooltip>
  );
}
