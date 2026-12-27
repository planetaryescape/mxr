import { useQuery } from "@tanstack/react-query";
import { useNavigate, useParams } from "@tanstack/react-router";
import { Mail, Search } from "lucide-react";
import type { KeyboardEvent } from "react";
import { useEffect, useRef, useState } from "react";

import { fetchSearch } from "@/features/search/api";
import type { MessageRowView } from "@/features/mailbox/types";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogTitle } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { KeyChip } from "@/components/KeyChip";
import { When } from "@/components/When";
import { useHoverChoice } from "@/hooks/useHoverChoice";
import { shownShortcut } from "@/lib/actions/definition";
import { useKeymapVersion } from "@/state/keymapStore";
import { formatChord } from "@/lib/keys/chord";
import { isComposingKey } from "@/lib/keys/composition";
import { focusActivePane } from "@/lib/keys/focusPane";
import { leaveLetter } from "@/lib/keys/letterFocus";
import { runReplaceableQuery } from "@/lib/requestCoordinator";
import { cn } from "@/lib/utils";
import { useMailboxPane } from "@/state/mailboxPaneStore";
import { useDaemonDown } from "@/lib/daemonAvailability";
import { useModals } from "@/state/modalStore";
import { pressedOverlayKey } from "@/lib/keys/overlayKeys";

export function SearchPalette() {
  const navigate = useNavigate();
  const open = useModals((state) => state.searchPaletteOpen);
  const setOpen = useModals((state) => state.setSearchPaletteOpen);
  const selected = useModals((state) => state.searchPaletteText);
  const daemonDown = useDaemonDown();
  const [query, setQuery] = useState("");
  const [debounced, setDebounced] = useState("");
  const [activeIndex, setActiveIndex] = useState(-1);
  const inputRef = useRef<HTMLInputElement>(null);
  const openedConversation = useRef(false);
  const onHover = useHoverChoice();
  useKeymapVersion();
  const allKey = shownShortcut("search-palette.all");

  useEffect(() => {
    if (!open) return;
    setActiveIndex(-1);
    if (selected) setQuery(selected);
    window.setTimeout(() => {
      inputRef.current?.focus();
      if (selected) inputRef.current?.select();
    }, 0);
  }, [open, selected]);

  useEffect(() => {
    const handle = window.setTimeout(() => setDebounced(query.trim()), 120);
    return () => window.clearTimeout(handle);
  }, [query]);

  const suggestions = useQuery({
    queryKey: ["search-palette", debounced, "mailbox-index"],
    queryFn: ({ signal }) =>
      runReplaceableQuery("search-palette", signal, (combinedSignal) =>
        fetchSearch(
          { q: debounced, mode: "lexical", sort: "relevance", scope: "messages", limit: 8 },
          { signal: combinedSignal },
        ),
      ),
    enabled: open && debounced.length > 1,
    staleTime: 15_000,
  });

  const reading = useParams({ strict: false, select: (params) => params.threadId });
  const found = suggestions.data?.groups.flatMap((group) => group.rows).slice(0, 8) ?? [];
  const rows =
    selected && query === selected ? found.filter((row) => row.thread_id !== reading) : found;
  const listed = query.trim().length > 1 && !suggestions.isLoading && rows.length > 0;
  const activeRowId = activeIndex >= 0 ? `search-palette-result-${activeIndex}` : undefined;

  useEffect(() => {
    setActiveIndex((current) => {
      if (rows.length === 0) return -1;
      return current >= rows.length ? rows.length - 1 : current;
    });
  }, [rows.length]);

  function close() {
    setOpen(false);
    setActiveIndex(-1);
  }

  function goToSearch() {
    const trimmed = query.trim();
    if (!trimmed) return;
    close();
    void navigate({ to: "/search", search: { q: trimmed, mode: "lexical" } });
  }

  function openRow(row: MessageRowView) {
    openedConversation.current = true;
    useMailboxPane.getState().setActivePane("reader");
    close();
    void navigate({
      to: "/m/$mailbox/$threadId",
      params: { mailbox: "inbox", threadId: row.thread_id },
    });
  }

  function move(delta: number) {
    if (rows.length === 0) return;
    setActiveIndex((current) => {
      const next = current + delta;
      if (next < 0) return rows.length - 1;
      if (next >= rows.length) return 0;
      return next;
    });
  }

  function handleKeyDown(event: KeyboardEvent) {
    if (isComposingKey(event)) return;
    if (pressedOverlayKey(event, "search-palette.down")) {
      event.preventDefault();
      event.stopPropagation();
      move(1);
    } else if (pressedOverlayKey(event, "search-palette.up")) {
      event.preventDefault();
      event.stopPropagation();
      move(-1);
    } else if (pressedOverlayKey(event, "search-palette.all")) {
      event.preventDefault();
      event.stopPropagation();
      goToSearch();
    } else if (pressedOverlayKey(event, "search-palette.open")) {
      event.preventDefault();
      event.stopPropagation();
      const row = activeIndex >= 0 ? rows[activeIndex] : undefined;
      if (row) openRow(row);
      else goToSearch();
    }
  }

  return (
    <Dialog open={open} onOpenChange={setOpen}>
      <DialogContent
        className="top-[18vh] max-h-[74vh] translate-y-0 gap-0 overflow-hidden rounded-2xl border-border/80 bg-popover p-0 shadow-2xl sm:max-w-[720px]"
        onKeyDownCapture={handleKeyDown}
        onCloseAutoFocus={(event) => {
          if (!openedConversation.current) return;
          // Radix would hand focus back to the list, and a focused list takes the keys back.
          openedConversation.current = false;
          event.preventDefault();
          leaveLetter();
          requestAnimationFrame(() => focusActivePane());
        }}
      >
        <DialogTitle className="sr-only">Search mail</DialogTitle>
        <div className="flex items-center border-b border-rule-soft px-4">
          <Search className="mr-2 size-3.5 shrink-0 text-text-2" />
          <Input
            ref={inputRef}
            value={query}
            onChange={(event) => {
              setQuery(event.target.value);
              setActiveIndex(-1);
            }}
            placeholder="Search your mail"
            aria-label="Search mail"
            role="combobox"
            aria-autocomplete="list"
            aria-expanded={listed}
            aria-controls={listed ? "search-palette-results" : undefined}
            aria-activedescendant={activeRowId}
            className="h-12 !border-0 bg-transparent px-0 text-sm !outline-none !ring-0 !ring-offset-0 shadow-none focus:outline-none focus-visible:!outline-none focus-visible:!ring-0 focus-visible:!ring-offset-0"
          />
        </div>

        <div className="max-h-[56vh] overflow-y-auto p-2">
          {query.trim().length <= 1 ? (
            <div className="px-3 py-8 text-center type-meta text-text-2">
              Type two letters or more.
            </div>
          ) : suggestions.isLoading ? (
            <div className="px-3 py-8 text-center type-meta text-text-2">Searching…</div>
          ) : listed ? (
            <div
              id="search-palette-results"
              className="grid gap-1"
              role="listbox"
              aria-label="Emails found"
            >
              {rows.map((row, index) => (
                <button
                  key={row.id}
                  id={`search-palette-result-${index}`}
                  type="button"
                  role="option"
                  aria-selected={activeIndex === index}
                  className={cn(
                    "grid w-full grid-cols-[24px_minmax(0,1fr)_auto] items-center gap-3 rounded-md border-l-2 px-3 py-2 type-body text-left outline-none",
                    activeIndex === index
                      ? "border-l-primary bg-accent text-accent-foreground ring-1 ring-ring"
                      : "border-l-transparent hover:bg-muted/70",
                  )}
                  onMouseMove={onHover(() => setActiveIndex(index))}
                  onClick={() => openRow(row)}
                  aria-label={`Open ${row.subject || "(no subject)"} from ${row.sender}`}
                >
                  <Mail className="size-3.5 text-text-2" />
                  <span className="min-w-0">
                    <span className="block truncate text-text-1">
                      {row.subject || "(no subject)"}
                    </span>
                    <span className="block truncate type-meta text-text-2">
                      {row.sender} · {row.snippet}
                    </span>
                  </span>
                  <time dateTime={row.date} title={row.date_full} className="type-meta text-text-2">
                    <When value={row.date} />
                  </time>
                </button>
              ))}
            </div>
          ) : (
            <div className="px-3 py-8 text-center type-meta text-text-2">
              {daemonDown
                ? "mxr isn't running. Your search works again when it is back."
                : found.length > 0
                  ? "Only the email you are reading has this text."
                  : "No match yet. Press Enter to search all your mail."}
            </div>
          )}
        </div>

        <div className="flex items-center justify-between gap-3 border-t border-border px-4 py-2 type-meta text-text-2">
          <span className="pointer-coarse:hidden">
            {activeRowId
              ? "Enter opens this email · "
              : query.trim()
                ? "Enter searches all mail · "
                : null}
            {listed ? "↑ ↓ choose · " : null}Esc close
          </span>
          <Button
            type="button"
            variant="outline"
            size="sm"
            onClick={goToSearch}
            disabled={!query.trim()}
          >
            Search all mail
            {allKey ? (
              <KeyChip className="pointer-coarse:hidden">{formatChord(allKey)}</KeyChip>
            ) : null}
          </Button>
        </div>
      </DialogContent>
    </Dialog>
  );
}
