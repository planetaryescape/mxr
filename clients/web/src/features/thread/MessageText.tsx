import { MoreHorizontal } from "lucide-react";
import { useMemo, useState, type ReactNode } from "react";

import { plural } from "@/lib/format";

import { findQuote } from "./context/askQuote";
import { useLinkFinder } from "./linkFinder";
import { LINK_MARK_ATTRIBUTE, sameLink } from "./linkHighlight";
import { normalizeSegments, splitMessageText, type Segment } from "./textSegments";
import { joinWrappedLines } from "./wrappedLines";

export function MessageText({
  text,
  showQuotes,
  showSignature,
  plain = false,
  highlight,
  highlightLink,
}: {
  text: string;
  showQuotes: boolean;
  showSignature: boolean;
  plain?: boolean;
  highlight?: string;
  highlightLink?: string;
}) {
  const segments = useMemo(() => normalizeSegments(splitMessageText(text)), [text]);
  return (
    <div
      data-testid="message-text"
      className={
        plain
          ? "max-w-[var(--reading-measure)] font-mono text-sm leading-6 text-text-1"
          : "type-reading max-w-[var(--reading-measure)] text-text-1"
      }
    >
      {segments.map((segment, index) => (
        <SegmentView
          // oxlint-disable-next-line react/no-array-index-key
          key={index}
          segment={segment}
          plain={plain}
          highlight={highlight}
          highlightLink={highlightLink}
          forceOpen={
            segment.kind === "quote"
              ? showQuotes
              : segment.kind === "signature"
                ? showSignature
                : true
          }
        />
      ))}
    </div>
  );
}

function SegmentView({
  segment,
  forceOpen,
  plain,
  highlight,
  highlightLink,
}: {
  segment: Segment;
  forceOpen: boolean;
  plain: boolean;
  highlight?: string;
  highlightLink?: string;
}) {
  const [open, setOpen] = useState(false);
  if (segment.kind === "text") {
    return (
      <Paragraphs
        text={plain ? segment.text : joinWrappedLines(segment.text)}
        highlight={highlight}
        highlightLink={highlightLink}
      />
    );
  }
  const expanded = forceOpen || open;
  const label = segment.kind === "quote" ? `${plural(segment.lines, "quoted line")}` : "Signature";
  if (!expanded) {
    return (
      <button
        type="button"
        onClick={() => setOpen(true)}
        title={
          segment.kind === "quote"
            ? "Show quoted text (Q shows all)"
            : "Show signature (S shows all)"
        }
        className="my-2 inline-flex items-center gap-1.5 rounded-md border border-border bg-muted/50 px-2 py-0.5 text-xs tabular-nums text-muted-foreground hover:border-border-strong hover:text-foreground"
      >
        <MoreHorizontal className="size-3.5" />
        {label}
      </button>
    );
  }
  return (
    <div
      className={
        segment.kind === "quote"
          ? "my-2 border-l-2 border-border-strong pl-3 text-muted-foreground"
          : "mt-3 text-sm text-muted-foreground"
      }
    >
      <Paragraphs
        text={plain ? segment.text : joinWrappedLines(stripQuoteMarks(segment.text))}
        highlightLink={highlightLink}
      />
      {!forceOpen ? (
        <button
          type="button"
          onClick={() => setOpen(false)}
          className="mt-1 text-xs tabular-nums text-muted-foreground hover:text-foreground"
        >
          Hide {segment.kind === "quote" ? "quoted text" : "signature"}
        </button>
      ) : null}
    </div>
  );
}

function stripQuoteMarks(text: string): string {
  return text
    .split("\n")
    .map((line) => line.replace(/^\s*>\s?/, ""))
    .join("\n");
}

function Paragraphs({
  text,
  highlight,
  highlightLink,
}: {
  text: string;
  highlight?: string;
  highlightLink?: string;
}) {
  const { tidy, range } = useMemo(() => {
    const cleaned = text.replace(/\n{3,}/g, "\n\n").replace(/^\n+|\n+$/g, "");
    return {
      tidy: cleaned,
      range: highlight ? findQuote(cleaned, highlight) : null,
    };
  }, [text, highlight]);
  return (
    <div className="whitespace-pre-wrap break-words [overflow-wrap:anywhere]">
      {range ? (
        <>
          <Linkified text={tidy.slice(0, range.start)} highlightLink={highlightLink} />
          <mark
            data-ask-quote=""
            className="rounded-[2px] border-b border-[var(--ask-mark-rule)] bg-[var(--ask-mark)] px-0.5 text-foreground [box-decoration-break:clone]"
          >
            <Linkified text={tidy.slice(range.start, range.end)} highlightLink={highlightLink} />
          </mark>
          <Linkified text={tidy.slice(range.end)} highlightLink={highlightLink} />
        </>
      ) : (
        <Linkified text={tidy} highlightLink={highlightLink} />
      )}
    </div>
  );
}

function Linkified({ text, highlightLink }: { text: string; highlightLink?: string }) {
  const findLinks = useLinkFinder();
  const nodes = useMemo(() => {
    if (!findLinks) return [text];
    const links = findLinks(text, { defaultProtocol: "https" });
    if (links.length === 0) return [text];
    const out: ReactNode[] = [];
    let cursor = 0;
    for (const link of links) {
      if (link.start > cursor) out.push(text.slice(cursor, link.start));
      const marked = highlightLink ? sameLink(link.href, highlightLink) : false;
      out.push(
        <a
          key={`${link.start}-${link.end}`}
          href={link.href}
          target="_blank"
          rel="noopener noreferrer"
          {...(marked ? { [LINK_MARK_ATTRIBUTE]: "" } : {})}
          className={
            marked
              ? "rounded-[2px] bg-[var(--ask-mark)] text-primary underline decoration-primary underline-offset-2 outline outline-2 outline-offset-2 outline-[var(--ask-mark-rule)]"
              : "text-primary underline decoration-primary/40 underline-offset-2 hover:decoration-primary"
          }
        >
          {text.slice(link.start, link.end)}
        </a>,
      );
      cursor = link.end;
    }
    if (cursor < text.length) out.push(text.slice(cursor));
    return out;
  }, [text, findLinks, highlightLink]);
  return <>{nodes}</>;
}
