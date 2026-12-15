import { ActionKey } from "@/components/ActionKey";
import { ArchiveRecoveryPanel } from "@/features/mail-actions/ArchiveRecoveryPanel";
import { useQuery } from "@tanstack/react-query";
import { Link, useRouterState } from "@tanstack/react-router";
import { ChevronRight, CircleDot, CircleHelp, PenSquare, Search } from "lucide-react";

import { Button } from "@/components/ui/button";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { Tip } from "@/components/Tip";
import { useAssistantUi } from "@/features/assistant/assistantStore";
import { newMessageIntent, useComposeUi } from "@/features/compose/composeUiStore";
import { fetchAdminStatus } from "@/features/diagnostics/api";
import { FreshnessIndicator } from "@/features/freshness/FreshnessIndicator";
import { lensesFromShell, resolveLens } from "@/features/mailbox/lenses";
import { useShellQuery } from "@/features/mailbox/useMailboxQuery";
import { fetchThread } from "@/features/mailbox/api";
import { useMediaQuery } from "@/hooks/useMediaQuery";
import { withKey } from "@/lib/actions/definition";
import { cn } from "@/lib/utils";
import { useModals } from "@/state/modalStore";
import { usePageTitleStore } from "@/state/pageTitleStore";
import { useKeymapVersion } from "@/state/keymapStore";

interface Crumb {
  label: string;
  to?: string;
}

const PAGE_TITLES: Record<string, string> = {
  now: "Now",
  messages: "Messages",
  notices: "Notices",
  records: "Records",
  desk: "Desk",
  todos: "Todos",
  search: "Search",
  drafts: "Drafts",
  "reply-queue": "Reply later",
  owed: "Owed replies",
  focus: "Focus & reply",
  snoozed: "Snoozed",
  screener: "Screener",
  newsletters: "Newsletters",
  arrivals: "Arrivals",
  subscriptions: "Subscriptions",
  analytics: "Analytics",
  rules: "Rules",
  accounts: "Accounts",
  onboarding: "Welcome",
  settings: "Settings",
  diagnostics: "Diagnostics",
  activity: "Activity",
  jobs: "Jobs",
  deliveries: "Deliveries",
  invites: "Calendar invites",
  sender: "Sender",
  compose: "Compose",
};

const THREAD_PLACES = new Set([
  "search",
  "desk",
  "messages",
  "todos",
  "notices",
  "newsletters",
  "records",
  "owed",
  "reply-queue",
  "snoozed",
]);

function threadIdInPath(parts: string[]): string | undefined {
  if (parts[0] === "newsletters" && parts[1] === "item") return undefined;
  if (parts[0] === "m") {
    return parts[1] === "label" || parts[1] === "saved" || parts[1] === "category"
      ? parts[3]
      : parts[2];
  }
  if (THREAD_PLACES.has(parts[0] ?? "")) return parts[1];
  return undefined;
}

function useBreadcrumb(path: string, search: string): Crumb[] {
  const shell = useShellQuery();
  const unmatched = useRouterState({ select: (s) => s.matches.length <= 1 });
  const pageTitle = usePageTitleStore((s) => s.title);
  const parts = path
    .split("/")
    .filter(Boolean)
    .map((part) => decodeURIComponent(part));
  const openThreadId = threadIdInPath(parts);
  const thread = useQuery({
    queryKey: ["thread", openThreadId ?? ""],
    queryFn: () => fetchThread(openThreadId ?? ""),
    enabled: false,
  });
  if (unmatched) return [{ label: "Not found" }];
  const subject = thread.data?.thread.subject || "Conversation";
  if (parts[0] === "m") {
    const lenses = lensesFromShell(shell.data);
    const route =
      parts[1] === "label"
        ? { kind: "label" as const, name: parts[2] ?? "" }
        : parts[1] === "category"
          ? { kind: "category" as const, categoryId: parts[2] ?? "" }
          : parts[1] === "saved"
            ? { kind: "saved" as const, slug: parts[2] ?? "" }
            : { kind: "system" as const, mailbox: parts[1] ?? "inbox" };
    const lens = resolveLens(route, lenses);
    const crumbs: Crumb[] = [{ label: lens?.label ?? "Mail", to: lens?.path }];
    if (openThreadId) crumbs.push({ label: subject });
    return crumbs;
  }
  const title = PAGE_TITLES[parts[0] ?? ""] ?? (parts[0] ? parts[0] : "mxr");
  if (parts[0] === "search") {
    const q = new URLSearchParams(search).get("q");
    const crumbs: Crumb[] = [
      { label: "Search", to: q ? `/search?q=${encodeURIComponent(q)}` : "/search" },
    ];
    if (q) crumbs.push({ label: `“${q}”`, to: `/search?q=${encodeURIComponent(q)}` });
    if (openThreadId) crumbs.push({ label: subject });
    return crumbs;
  }
  if (THREAD_PLACES.has(parts[0] ?? "")) {
    const crumbs: Crumb[] = [{ label: title, to: `/${parts[0]}` }];
    if (openThreadId) crumbs.push({ label: subject });
    if (parts[0] === "newsletters" && parts[1] === "item") crumbs.push({ label: "Reader" });
    return crumbs;
  }
  if (parts[0] === "settings" && parts[1] === "all") return [{ label: "Settings" }];
  if (parts.length > 1 && parts[0] !== "sender") {
    return [{ label: title, to: `/${parts[0]}` }, { label: pageTitle ?? humanize(parts[1] ?? "") }];
  }
  if (parts[0] === "sender" && parts[1]) return [{ label: title }, { label: parts[1] }];
  return [{ label: title }];
}

const ACRONYMS = new Set(["llm", "mcp", "api", "imap", "smtp", "ai"]);

function humanize(value: string): string {
  const words = value
    .split(/[-_]/)
    .map((word) => (ACRONYMS.has(word.toLowerCase()) ? word.toUpperCase() : word));
  const text = words.join(" ");
  return text.charAt(0).toUpperCase() + text.slice(1);
}

const PHONE_QUERY = "(max-width: 639px)";

export function Topbar() {
  useKeymapVersion();
  const location = useRouterState({ select: (s) => s.location });
  const setSearchOpen = useModals((state) => state.setSearchPaletteOpen);
  const setHelpOpen = useModals((state) => state.setHelpOpen);
  const crumbs = useBreadcrumb(location.pathname, location.searchStr ?? "");
  const pageTitle = usePageTitleStore((s) => s.title);
  const repeatsTitle = crumbs.length === 1 && crumbs[0]?.label === pageTitle;
  const visible = repeatsTitle ? [] : crumbs;
  const { data: status } = useQuery({
    queryKey: ["admin-status-is-demo"],
    queryFn: fetchAdminStatus,
    staleTime: 60_000,
    refetchOnWindowFocus: false,
  });
  const isDemo = Boolean((status as { is_demo?: boolean } | undefined)?.is_demo);
  const phone = useMediaQuery(PHONE_QUERY);

  return (
    <div className="flex w-full min-w-0 items-center gap-3 max-sm:has-[[data-archive-recovery]]:gap-1.5">
      <nav
        aria-label="Breadcrumb"
        className="flex min-w-0 flex-1 items-center gap-1 text-sm max-sm:flex-none max-sm:[&>span:not([data-demo])]:hidden"
      >
        {visible.map((crumb, index) => {
          const last = index === visible.length - 1;
          const fit = last ? "min-w-0" : "max-w-[40%] shrink-0";
          return (
            // oxlint-disable-next-line react/no-array-index-key -- crumbs are positional
            <span key={`${crumb.label}-${index}`} className={cn("flex items-center gap-1", fit)}>
              {index > 0 ? <ChevronRight className="size-3.5 shrink-0 text-faint" /> : null}
              {crumb.to && !last ? (
                <Link
                  to={crumb.to}
                  className="min-w-0 truncate text-muted-foreground hover:text-foreground"
                >
                  {crumb.label}
                </Link>
              ) : (
                <span
                  className={
                    last
                      ? "truncate font-semibold text-foreground"
                      : "truncate text-muted-foreground"
                  }
                  aria-current={last ? "page" : undefined}
                >
                  {crumb.label}
                </span>
              )}
            </span>
          );
        })}
        {isDemo ? (
          <span
            data-demo
            className="ml-2 shrink-0 rounded-sm border border-warning/50 px-1.5 font-mono text-2xs uppercase tracking-wider text-warning"
            title="Demo profile: no real mail is touched"
          >
            demo
          </span>
        ) : null}
      </nav>

      {phone ? <FreshnessIndicator compact /> : null}

      <Button
        type="button"
        variant="outline"
        className="h-8 w-[min(360px,34vw)] min-w-0 shrink justify-start max-sm:w-auto max-sm:flex-1 gap-2 px-2.5 text-left text-sm font-normal text-muted-foreground"
        onClick={() => setSearchOpen(true)}
        aria-label="Search mail"
      >
        <Search className="size-3.5" />
        <span className="min-w-0 flex-1 truncate">Search mail</span>
        <ActionKey id="shell.search-palette" />
      </Button>

      {phone ? (
        <Tip label="Keyboard help">
          <Button
            type="button"
            size="sm"
            variant="ghost"
            className="h-8 w-8 shrink-0 p-0"
            onClick={() => setHelpOpen(true)}
            aria-label="Keyboard help"
          >
            <CircleHelp className="size-4" />
          </Button>
        </Tip>
      ) : null}

      <AssistantToggle />
      <ArchiveRecoveryPanel />

      <Tooltip>
        <TooltipTrigger asChild>
          <Button
            size="sm"
            variant="secondary"
            className="shrink-0 border-t border-primary/35 shadow-sm shadow-black/5"
            onClick={() => useComposeUi.getState().openCompose(newMessageIntent(), "overlay")}
            aria-label="Compose new email"
          >
            <PenSquare className="size-3.5" />
            <span className="hidden md:inline">Compose</span>
          </Button>
        </TooltipTrigger>
        <TooltipContent>{withKey("Compose", "shell.compose")}</TooltipContent>
      </Tooltip>
    </div>
  );
}

function AssistantToggle() {
  useKeymapVersion();
  const open = useAssistantUi((s) => s.open);
  const toggle = useAssistantUi((s) => s.toggle);
  return (
    <Tooltip>
      <TooltipTrigger asChild>
        <Button
          type="button"
          size="sm"
          variant="ghost"
          className={cn("h-8 w-8 shrink-0 p-0", open && "bg-muted text-primary")}
          onClick={() => toggle("pointer")}
          aria-pressed={open}
          aria-label="Assistant"
        >
          <CircleDot className="size-4" />
        </Button>
      </TooltipTrigger>
      <TooltipContent>{withKey("Assistant", "assistant.toggle")}</TooltipContent>
    </Tooltip>
  );
}
