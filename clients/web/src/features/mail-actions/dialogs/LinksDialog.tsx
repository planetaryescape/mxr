import { useQuery } from "@tanstack/react-query";
import { Copy, ExternalLink, Link as LinkIcon } from "lucide-react";
import { find as findLinks } from "linkifyjs";
import { useEffect, useMemo, useRef, useState } from "react";
import { toast } from "sonner";

import { ActionKey } from "@/components/ActionKey";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { fetchThread } from "@/features/mailbox/api";
import type { MessageBodyView } from "@/features/mailbox/types";
import { useHoverChoice } from "@/hooks/useHoverChoice";
import { cn } from "@/lib/utils";

import { describeTarget } from "../mailVerbs";
import type { MailTarget } from "../target";
import { pressedOverlayKey } from "@/lib/keys/overlayKeys";

export interface ExtractedLink {
  href: string;
  text: string;
}

const SAFE_PROTOCOLS = new Set(["http:", "https:", "mailto:"]);

export function extractLinks(bodies: MessageBodyView[]): ExtractedLink[] {
  const seen = new Map<string, ExtractedLink>();
  const add = (href: string, text: string) => {
    let url: URL;
    try {
      url = new URL(href);
    } catch {
      return;
    }
    if (!SAFE_PROTOCOLS.has(url.protocol)) return;
    const key = url.toString();
    const label = text.replace(/\s+/g, " ").trim();
    const existing = seen.get(key);
    if (!existing || (!existing.text && label)) seen.set(key, { href: key, text: label });
  };
  for (const body of bodies) {
    if (body.text_html) {
      const doc = new DOMParser().parseFromString(body.text_html, "text/html");
      for (const anchor of Array.from(doc.querySelectorAll("a[href]"))) {
        add(anchor.getAttribute("href") ?? "", anchor.textContent ?? "");
      }
    }
    const text = body.reader_text ?? body.text_plain ?? "";
    for (const match of findLinks(text, { defaultProtocol: "https" })) add(match.href, "");
  }
  return [...seen.values()];
}

function openLink(link: ExtractedLink | undefined) {
  if (!link) return;
  window.open(link.href, "_blank", "noopener,noreferrer");
}

export function LinksDialog({ target, onClose }: { target: MailTarget; onClose: () => void }) {
  const thread = useQuery({
    queryKey: ["thread", target.threadId],
    queryFn: () => fetchThread(target.threadId ?? ""),
    enabled: Boolean(target.threadId),
  });
  const links = useMemo(() => extractLinks(thread.data?.bodies ?? []), [thread.data]);
  const [index, setIndex] = useState(0);
  const listRef = useRef<HTMLUListElement>(null);
  const onHover = useHoverChoice();

  const ready = links.length > 0;
  useEffect(() => {
    if (ready) listRef.current?.querySelector<HTMLElement>("button")?.focus();
  }, [ready]);

  const moveTo = (next: number, options?: FocusOptions) => {
    setIndex(next);
    listRef.current?.querySelector<HTMLElement>(`[data-index="${next}"] button`)?.focus(options);
  };

  const copy = (link: ExtractedLink | undefined) => {
    if (!link) return;
    void navigator.clipboard
      .writeText(link.href)
      .then(() => toast.success("Link copied"))
      .catch(() => toast.error("Couldn't copy to the clipboard"));
  };

  return (
    <Dialog open onOpenChange={(next) => !next && onClose()}>
      <DialogContent
        className="max-w-2xl"
        onKeyDown={(event) => {
          if (pressedOverlayKey(event, "overlay.down")) {
            event.preventDefault();
            moveTo(Math.min(links.length - 1, index + 1));
          } else if (pressedOverlayKey(event, "overlay.up")) {
            event.preventDefault();
            moveTo(Math.max(0, index - 1));
          } else if (event.key === "Enter" && event.target instanceof HTMLButtonElement) {
            return;
          } else if (pressedOverlayKey(event, "links.open")) {
            event.preventDefault();
            openLink(links[index]);
          } else if (pressedOverlayKey(event, "links.copy")) {
            event.preventDefault();
            copy(links[index]);
          }
        }}
      >
        <DialogHeader>
          <DialogTitle>Links</DialogTitle>
          <DialogDescription className="truncate">{describeTarget(target)}</DialogDescription>
        </DialogHeader>
        {thread.isLoading ? (
          <div className="grid gap-1">
            {Array.from({ length: 4 }, (_, i) => (
              <div key={i} className="h-10 animate-pulse rounded-sm bg-muted/60" />
            ))}
          </div>
        ) : thread.isError ? (
          <div role="alert" className="space-y-2 py-4 text-center text-sm text-danger">
            <p>Could not load links from this conversation.</p>
            <button
              type="button"
              onClick={() => void thread.refetch()}
              className="type-meta text-text-2 underline underline-offset-2 hover:text-text-1"
            >
              Try again
            </button>
          </div>
        ) : links.length === 0 ? (
          <p className="py-6 text-center text-sm text-muted-foreground">
            This conversation has no links.
          </p>
        ) : (
          <ul ref={listRef} aria-label="Links" className="-m-1 max-h-[55vh] overflow-auto p-1">
            {links.map((link, i) => (
              <li
                key={link.href}
                data-index={i}
                onMouseMove={onHover(() => moveTo(i, { preventScroll: true }))}
                className={cn(
                  "group flex items-center gap-1 rounded-md pr-2",
                  i === index ? "bg-accent" : "hover:bg-accent/60",
                )}
              >
                <button
                  type="button"
                  tabIndex={i === index ? 0 : -1}
                  onFocus={() => setIndex(i)}
                  onClick={() => openLink(link)}
                  className="flex min-w-0 flex-1 cursor-pointer items-center gap-3 rounded-md px-3 py-2 text-left"
                >
                  <LinkIcon aria-hidden className="size-3.5 shrink-0 text-muted-foreground" />
                  <span className="min-w-0 flex-1">
                    {link.text ? <span className="block truncate text-sm">{link.text}</span> : null}
                    <span className="block truncate text-xs tabular-nums text-muted-foreground">
                      {link.href}
                    </span>
                  </span>
                  <ExternalLink aria-hidden className="size-3.5 text-muted-foreground" />
                </button>
                <button
                  type="button"
                  aria-label={`Copy ${link.text || link.href}`}
                  title="Copy link (y)"
                  tabIndex={i === index ? 0 : -1}
                  onClick={() => copy(link)}
                  className="invisible grid size-7 shrink-0 cursor-pointer place-items-center rounded-sm text-muted-foreground hover:text-foreground focus-visible:visible group-focus-within:visible group-hover:visible pointer-coarse:visible pointer-coarse:size-11"
                >
                  <Copy aria-hidden className="size-3.5" />
                </button>
              </li>
            ))}
          </ul>
        )}
        <p className="flex items-center gap-2 text-2xs text-muted-foreground pointer-coarse:hidden">
          <ActionKey id="overlay.down" />
          <ActionKey id="overlay.up" /> move <ActionKey id="links.open" /> open{" "}
          <ActionKey id="links.copy" /> copy
        </p>
      </DialogContent>
    </Dialog>
  );
}
