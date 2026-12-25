import { Bookmark, ChevronRight, ExternalLink, Newspaper } from "lucide-react";
import { memo, type ReactNode } from "react";

import { ModeMarks } from "@/components/ModeMark";
import { SourceFiled } from "@/components/SourceFiled";
import { Row, RowVerb, type LampVia } from "@/components/Row";
import { otherModes, type ThreadModes } from "@/features/modes/membership";
import { shownShortcut } from "@/lib/actions/definition";
import { cn } from "@/lib/utils";

import type { ReadingItem, ReadingLink } from "./api";
import { domainLabel, minutesLabel } from "./readingView";
import { useKeymapVersion } from "@/state/keymapStore";

export interface RowHandlers {
  onPoint: (key: string) => void;
  onFocus: (key: string) => void;
  onRead: (key: string) => void;
  onLater: (key: string) => void;
  onLetGo: (item: ReadingItem) => void;
  onUnsubscribe: (item: ReadingItem) => void;
  onToggleLinks: (key: string) => void;
}

function readLink(key: string, handlers: RowHandlers, label: string) {
  return (content: ReactNode, className: string) => (
    <a
      href={`/newsletters/item/${encodeURIComponent(key)}`}
      aria-label={label}
      onFocus={() => handlers.onFocus(key)}
      onClick={(event) => {
        event.preventDefault();
        handlers.onRead(key);
      }}
      className={cn(className, "focus-visible:ring-2 focus-visible:ring-signal")}
    >
      {content}
    </a>
  );
}

export const ReadingIssueRow = memo(function ReadingIssueRow({
  item,
  index,
  lit,
  via,
  fading,
  shelf,
  modes,
  handlers,
}: {
  item: ReadingItem;
  index: number;
  lit: boolean;
  via: LampVia;
  fading: boolean;
  shelf?: boolean;
  modes?: ThreadModes;
  handlers: RowHandlers;
}) {
  useKeymapVersion();
  const meta = [item.source, minutesLabel(item.minutes)].filter(Boolean).join(" · ");
  const canUnsubscribe = Boolean(item.unsubscribe_offer) && !shelf;
  return (
    <Row
      accountId={item.account_id}
      data-testid="reading-item"
      data-index={index}
      data-key={item.item_key}
      data-thread={item.thread_id}
      data-sender={item.sender_email}
      data-focused={lit ? "true" : undefined}
      aria-current={lit ? "true" : undefined}
      lit={lit}
      via={via}
      land={[item.thread_id, item.message_id]}
      className={cn(fading && !shelf && "reading-fading")}
      onMouseDown={() => handlers.onPoint(item.item_key)}
      lead={<Newspaper aria-hidden className="size-4 shrink-0 text-text-3" strokeWidth={1.75} />}
      primary={item.title}
      wrap="phone"
      secondary={
        item.source_filed_at ? (
          <>
            <span className="hidden sm:inline">
              <SourceFiled value={item.source_filed_at} />
              {item.standfirst || item.engagement ? " · " : null}
            </span>
            {item.standfirst || item.engagement}
          </>
        ) : (
          item.standfirst || item.engagement || undefined
        )
      }
      renderMain={readLink(item.item_key, handlers, `${item.source}: ${item.title}`)}
      secondaryDesktopOnly={!item.standfirst && !item.engagement}
      trail={
        <>
          {item.on_later ? (
            <Bookmark aria-label="On Read later" className="size-3.5" strokeWidth={1.75} />
          ) : null}
          <ModeMarks modes={otherModes(modes, "reading")} />
        </>
      }
      time={
        <span data-testid="reading-meta" className="hidden whitespace-nowrap sm:inline">
          {meta}
        </span>
      }
      verbs={
        <>
          <RowVerb
            keys={shownShortcut("reading.read")}
            label="read"
            className="max-sm:hidden"
            testId="reading-read"
            onClick={() => handlers.onRead(item.item_key)}
          />
          <RowVerb
            keys={shownShortcut("reading.later")}
            label="read later"
            short="later"
            testId="reading-later"
            onClick={() => handlers.onLater(item.item_key)}
          />
          <RowVerb
            keys={shownShortcut("reading.let-go")}
            label="let go"
            short="let go"
            testId="reading-let-go"
            onClick={() => handlers.onLetGo(item)}
          />
          {canUnsubscribe ? (
            <RowVerb
              keys={shownShortcut("reading.unsubscribe")}
              label="unsubscribe"
              testId="reading-row-unsubscribe"
              onClick={() => handlers.onUnsubscribe(item)}
            />
          ) : null}
        </>
      }
      hint={
        item.source_filed_at ? (
          <div className="ml-10 mb-1 sm:hidden">
            <SourceFiled value={item.source_filed_at} />
          </div>
        ) : undefined
      }
    />
  );
});

export const ReadingLinkRow = memo(function ReadingLinkRow({
  link,
  index,
  lit,
  via,
  handlers,
  hint,
}: {
  link: ReadingLink;
  index: number;
  lit: boolean;
  via: LampVia;
  handlers: RowHandlers;
  hint?: ReactNode;
}) {
  useKeymapVersion();
  return (
    <Row
      data-testid="reading-link"
      data-index={index}
      data-key={link.item_key}
      data-focused={lit ? "true" : undefined}
      aria-current={lit ? "true" : undefined}
      lit={lit}
      via={via}
      className="ml-6"
      hint={hint}
      onMouseDown={(event) => {
        event.stopPropagation();
        handlers.onPoint(link.item_key);
      }}
      lead={<ChevronRight aria-hidden className="size-4 shrink-0 text-text-3" strokeWidth={1.75} />}
      primary={link.title}
      wrap="phone"
      secondary={link.blurb || undefined}
      renderMain={readLink(link.item_key, handlers, link.title)}
      trail={
        <>
          {link.on_later ? (
            <Bookmark aria-label="On Read later" className="size-3.5" strokeWidth={1.75} />
          ) : null}
          {link.article_cached ? (
            <ExternalLink aria-label="Article saved" className="size-3.5" strokeWidth={1.75} />
          ) : null}
          <span className="hidden max-w-[12rem] truncate sm:inline">
            {domainLabel(link.domain, link.tracked)}
          </span>
        </>
      }
      verbs={
        <>
          <RowVerb
            keys={shownShortcut("reading.read")}
            label="read"
            className="max-sm:hidden"
            onClick={() => handlers.onRead(link.item_key)}
          />
          <RowVerb
            keys={shownShortcut("reading.later")}
            label="read later"
            short="later"
            onClick={() => handlers.onLater(link.item_key)}
          />
        </>
      }
    />
  );
});
