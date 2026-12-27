import { Tip } from "@/components/Tip";
import { withKey } from "@/lib/actions/definition";
import { ActionKey } from "@/components/ActionKey";
import { Bookmark, BookmarkPlus, ListFilter, Search, X } from "lucide-react";
import { useEffect, useRef, type RefObject } from "react";

import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import type { RuntimeAccount } from "@/features/compose/api";
import { plural } from "@/lib/format";
import { pressedOverlayKey } from "@/lib/keys/overlayKeys";
import { parseSearchTokens, removeSearchToken } from "@/lib/searchSyntax";
import { cn } from "@/lib/utils";
import { isComposingKey } from "@/lib/keys/overlayKeys";
import { useMailboxPane } from "@/state/mailboxPaneStore";
import type { SearchAggregationRow, SearchGroupBy, SearchMode, SearchSort } from "./api";
import { Segmented } from "@/components/Segmented";
import { CompactSelect } from "./SearchControls";
import { facetOperator, facetValue, quoteIfNeeded, shortFacet } from "./searchFacets";
import type { Scope, SearchUpdate, Verdict } from "./searchRouteParams";
import { SyntaxHelp } from "./SyntaxHelp";
import { useKeymapVersion } from "@/state/keymapStore";

export function SearchToolbar({
  q,
  draft,
  setDraft,
  inputRef,
  mode,
  sort,
  scope,
  verdict,
  groupBy,
  account,
  realAccounts,
  facetGroups,
  update,
  filtersOpen,
  filterFocusRequest,
  onFiltersToggle,
  onSaveClick,
  onManageClick,
}: {
  q: string;
  draft: string;
  setDraft: (value: string) => void;
  inputRef: RefObject<HTMLInputElement | null>;
  mode: SearchMode;
  sort: SearchSort | undefined;
  scope: Scope;
  verdict: Verdict | undefined;
  groupBy: SearchGroupBy;
  account: string | undefined;
  realAccounts: RuntimeAccount[];
  facetGroups: SearchAggregationRow[] | undefined;
  update: (next: SearchUpdate) => void;
  filtersOpen: boolean;
  filterFocusRequest: number;
  onFiltersToggle: () => void;
  onSaveClick: () => void;
  onManageClick: () => void;
}) {
  useKeymapVersion();
  const setActivePane = useMailboxPane((s) => s.setActivePane);
  const filtersRef = useRef<HTMLDivElement>(null);
  const filterButtonRef = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    if (filtersOpen && filterFocusRequest > 0)
      filtersRef.current?.querySelector<HTMLElement>('[role="combobox"]')?.focus();
  }, [filtersOpen, filterFocusRequest]);
  const tokens = parseSearchTokens(q);
  const narrowed = [
    scope !== "threads",
    sort !== undefined && sort !== (scope === "triage" ? "verdict" : "relevance"),
    verdict !== undefined,
    account !== undefined,
  ].filter(Boolean).length;

  return (
    <div data-touch-pane="" className="pt-0.5">
      <div className="flex flex-wrap items-center gap-x-4 gap-y-2.5">
        <form
          className="flex min-w-0 flex-1 basis-96 items-center gap-2"
          onSubmit={(event) => {
            event.preventDefault();
            update({ q: draft.trim() });
            inputRef.current?.blur();
            setActivePane("mailbox");
          }}
        >
          <div className="relative min-w-0 flex-1">
            <Search className="pointer-events-none absolute left-3 top-1/2 size-4 -translate-y-1/2 text-text-2" />
            <Input
              ref={inputRef}
              aria-label="Search your mail"
              value={draft}
              onChange={(event) => setDraft(event.target.value)}
              onKeyDown={(event) => {
                if (isComposingKey(event)) return;
                if (event.key === "Escape") {
                  event.currentTarget.blur();
                  setActivePane("mailbox");
                }
              }}
              placeholder="invoice has:attachment newer_than:30d"
              className="h-10 pl-9 text-sm"
            />
          </div>
          <SyntaxHelp />
          <Button
            type="button"
            variant="outline"
            size="sm"
            className="h-10"
            disabled={!q.trim()}
            onClick={onSaveClick}
            aria-label="Save search"
          >
            <BookmarkPlus className="size-4" /> <span className="hidden @lg:inline">Save</span>
          </Button>
          <Tip label="Manage saved searches">
            <Button
              type="button"
              variant="ghost"
              size="icon"
              className="size-10"
              aria-label="Manage saved searches"
              onClick={onManageClick}
            >
              <Bookmark className="size-4" />
            </Button>
          </Tip>
        </form>
        <div className="flex flex-wrap items-center gap-2">
          <Segmented
            label="Search by"
            value={mode}
            options={[
              ["lexical", "Words"],
              ["hybrid", "Words and meaning"],
              ["semantic", "Meaning"],
            ]}
            onChange={(value) => update({ mode: value as SearchMode })}
          />
          <Button
            type="button"
            variant="ghost"
            size="sm"
            aria-expanded={filtersOpen}
            aria-label={`Filters${narrowed > 0 ? ` · ${narrowed}` : ""}`}
            ref={filterButtonRef}
            aria-keyshortcuts="g f"
            title={withKey("Filters", "list.filter")}
            onClick={onFiltersToggle}
            className="type-body h-7 gap-1.5 px-2 font-normal text-text-2 hover:bg-ink-lamp hover:text-text-1"
          >
            <ListFilter aria-hidden className="size-4" strokeWidth={1.75} />
            Filters{narrowed > 0 ? ` · ${narrowed}` : ""}
            <ActionKey id="list.filter" />
          </Button>
        </div>
      </div>
      {/* Plain words alone are the title and the box; chips earn their place once an operator is in. */}
      {tokens.some((token) => token.kind === "operator") ? (
        <div className="mt-2 flex flex-wrap gap-1.5">
          {tokens.map((token) => (
            <button
              key={token.raw}
              type="button"
              onClick={() => update({ q: removeSearchToken(q, token) })}
              className={cn(
                "type-meta inline-flex items-center gap-1 rounded-md border px-2 py-0.5",
                token.kind === "operator"
                  ? "border-primary/40 bg-primary-muted/50 text-text-1"
                  : "border-border text-text-2",
              )}
              aria-label={`Remove ${token.label}`}
            >
              {token.label}
              <X className="size-3" />
            </button>
          ))}
        </div>
      ) : null}
      {filtersOpen ? (
        <div
          ref={filtersRef}
          className="mt-2 flex flex-wrap items-center gap-2"
          data-testid="search-filters"
          onKeyDown={(event) => {
            if (!pressedOverlayKey(event, "popover.close") || event.defaultPrevented) return;
            event.preventDefault();
            onFiltersToggle();
            filterButtonRef.current?.focus();
          }}
        >
          <CompactSelect
            label="Show"
            value={scope}
            onChange={(value) =>
              update({
                scope: value as Scope,
                sort: value === "triage" ? "verdict" : sort === "verdict" ? null : sort,
              })
            }
            options={[
              ["threads", "Conversations"],
              ["messages", "Messages"],
              ["attachments", "Attachments"],
              ["triage", "What needs you"],
            ]}
          />
          <CompactSelect
            label="Sort"
            value={sort ?? "default"}
            onChange={(value) =>
              update({ sort: value === "default" ? null : (value as SearchSort) })
            }
            options={[
              ["default", "Usual order"],
              ["relevance", "Closest match"],
              ["newest", "Newest"],
              ["oldest", "Oldest"],
              ...(scope === "triage"
                ? ([["verdict", "Needs you first"]] as [string, string][])
                : []),
            ]}
          />
          {scope === "triage" ? (
            <CompactSelect
              label="Kind"
              value={verdict ?? "ALL"}
              onChange={(value) => update({ verdict: value === "ALL" ? null : (value as Verdict) })}
              options={[
                ["ALL", "Any"],
                ["ACTION", "Needs you"],
                ["FYI", "Good to know"],
                ["ROUTINE", "Routine"],
              ]}
            />
          ) : null}
          {realAccounts.length > 1 ? (
            <CompactSelect
              label="Account"
              value={account ?? "ALL"}
              onChange={(value) => update({ account: value === "ALL" ? null : value })}
              options={[
                ["ALL", "All accounts"],
                ...realAccounts.map(
                  (row) => [row.account_id, row.email || row.name] as [string, string],
                ),
              ]}
            />
          ) : null}
        </div>
      ) : null}
      {filtersOpen && q && (facetGroups?.length ?? 0) > 1 ? (
        <div className="mt-2.5 flex items-center gap-1.5 overflow-x-auto pb-0.5">
          <CompactSelect
            label="Narrow by"
            value={groupBy}
            onChange={(value) => update({ groupBy: value as SearchGroupBy })}
            options={[
              ["from", "Sender"],
              ["list", "Mailing list"],
              ["category", "Category"],
            ]}
          />
          {(facetGroups ?? []).slice(0, 10).map((row) => (
            <button
              key={row.key}
              type="button"
              title={`${row.label}: ${plural(row.count, "message")}, ${row.unread} unread`}
              onClick={() =>
                update({
                  q: `${q} ${facetOperator(groupBy)}:${quoteIfNeeded(facetValue(row.key, row.label))}`.trim(),
                })
              }
              className="inline-flex shrink-0 items-center gap-1.5 rounded-sm border border-border type-meta px-2.5 py-1 text-text-1 hover:bg-ink-lamp"
            >
              <span className="max-w-[16ch] truncate">{shortFacet(row.label)}</span>
              {/* Counts are messages; beside any other unit they would not add up to the rows. */}
              {scope === "messages" ? (
                <span className="type-meta text-text-2">{row.count}</span>
              ) : null}
            </button>
          ))}
        </div>
      ) : null}
    </div>
  );
}
