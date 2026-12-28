import { rowName } from "@/features/mail-actions/undoNotice";
import { ChevronDown, MoreHorizontal, Reply, ReplyAll, Forward, Star } from "lucide-react";
import { forwardRef, useMemo, useState, type ReactNode } from "react";

import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { replyIntent, useComposeUi } from "@/features/compose/composeUiStore";
import { performMailAction } from "@/features/mail-actions/mailMutations";
import type { AddressView, MessageBodyView, MessageRowView } from "@/features/mailbox/types";
import { formatLongDate, parseAddress, plural } from "@/lib/format";
import { Avatar } from "@/components/Avatar";
import { cn } from "@/lib/utils";
import { useMailboxPane } from "@/state/mailboxPaneStore";
import {
  emailHtmlThemeForSender,
  useUiPrefs,
  type ExplicitEmailHtmlTheme,
  type EmailHtmlTheme,
  type ReaderView,
} from "@/state/uiPrefsStore";

import { AttachmentActions } from "./AttachmentActions";
import { CodeCard } from "./CodeCard";
import { splitHtmlQuote } from "./htmlQuote";
import { useInlineImages } from "./inlineImages";
import { InviteCard } from "./InviteCard";
import { HtmlMessage } from "./HtmlMessage";
import { MessageText } from "./MessageText";
import { ParcelCard } from "./ParcelCard";
import { PrivacyLine } from "./privacy/PrivacyLine";
import { Received } from "@/components/When";

export interface MessageCardProps {
  message: MessageRowView;
  body?: MessageBodyView;
  expanded: boolean;
  focused: boolean;
  view: ReaderView;
  showQuotes: boolean;
  showSignature: boolean;
  remoteAllowedForThread: boolean;
  askQuote?: string;
  highlightLink?: string;
  onToggle: () => void;
  onAllowRemote: () => void;
  onShowFormatted: () => void;
  onShowHeaders: () => void;
}

export const MessageCard = forwardRef<HTMLElement, MessageCardProps>(function MessageCard(
  {
    message,
    body,
    expanded,
    focused,
    view,
    showQuotes,
    showSignature,
    remoteAllowedForThread,
    askQuote,
    highlightLink,
    onToggle,
    onAllowRemote,
    onShowFormatted,
    onShowHeaders,
  },
  ref,
) {
  const sender = parseAddress(message.sender_detail ?? message.sender);
  const name = message.sender || sender.name || sender.email || "Unknown sender";
  const email = message.sender_detail ?? sender.email ?? "";
  const appearance = useEmailAppearance(sender.email);

  if (!expanded) {
    return (
      <section
        ref={ref}
        data-testid="thread-message"
        data-message-id={message.id}
        data-focused={focused || undefined}
        data-collapsed="true"
        className={cn("group relative border-b border-rule-soft", focused && "bg-ink-lamp")}
      >
        {focused ? (
          <span aria-hidden className="absolute inset-y-2 left-0 w-0.5 bg-signal" />
        ) : null}
        <button
          type="button"
          onClick={onToggle}
          aria-expanded={false}
          className="grid w-full grid-cols-[32px_minmax(0,auto)_minmax(0,1fr)_auto] items-center gap-3 px-5 py-2.5 text-left hover:bg-ink-lamp"
        >
          <Avatar name={name} />
          <span
            className={cn("type-body truncate", message.unread ? "font-semibold" : "font-medium")}
          >
            {name}
          </span>
          <span className="type-body truncate text-text-2">{message.snippet}</span>
          <time
            dateTime={message.date}
            title={message.date_full}
            className="type-meta shrink-0 whitespace-nowrap text-text-2"
          >
            <Received value={message.date} />
          </time>
        </button>
      </section>
    );
  }

  const attachments = (body?.attachments ?? []).filter((attachment) => !attachment.content_id);
  const calendar = body?.metadata?.calendar;

  return (
    <section
      ref={ref}
      data-testid="thread-message"
      data-message-id={message.id}
      data-focused={focused || undefined}
      className="relative border-b border-rule-soft"
    >
      {focused ? <span aria-hidden className="absolute inset-y-2 left-0 w-0.5 bg-signal" /> : null}
      {/* In a narrow pane the header is a grid: the arrival takes its own line under the
          sender and address, so the name never shares a line with it. In a wide pane
          it is one row. */}
      <header className="flex items-start gap-3 px-5 pb-2 pt-4 @max-lg:grid @max-lg:grid-cols-[auto_minmax(0,1fr)_auto] @max-lg:gap-x-3 @max-lg:gap-y-1">
        <Avatar name={name} size="lg" className="@max-lg:col-start-1 @max-lg:row-start-1" />
        <div className="min-w-0 flex-1 @max-lg:col-start-2 @max-lg:row-start-1">
          <button
            type="button"
            onClick={onToggle}
            aria-expanded
            className="block min-h-6 w-full text-left pointer-coarse:min-h-11"
          >
            <span className="flex flex-wrap items-baseline gap-x-2">
              <span className={cn("text-base", message.unread ? "font-semibold" : "font-medium")}>
                {name}
              </span>
              {email && email !== name ? (
                <span className="truncate text-xs tabular-nums text-muted-foreground">{email}</span>
              ) : null}
            </span>
          </button>
          <Recipients to={message.to} cc={message.cc} bcc={message.bcc} />
        </div>
        <time
          dateTime={message.date}
          title={formatLongDate(message.date)}
          className="shrink-0 whitespace-nowrap text-xs tabular-nums text-text-2 @max-lg:col-start-2 @max-lg:row-start-2 @max-lg:justify-self-start @lg:-mr-1"
        >
          <Received value={message.date} />
        </time>
        <span className="flex shrink-0 items-center gap-1 @max-lg:col-start-3 @max-lg:row-start-1">
          <MessageAction
            label={message.starred ? "Unstar message" : "Star message"}
            onClick={() =>
              void performMailAction(message.starred ? "unstar" : "star", [message.id], {
                name: rowName(message),
              })
            }
          >
            <Star
              className={cn(
                "size-3.5",
                message.starred ? "fill-text-2 text-text-2" : "text-muted-foreground",
              )}
            />
          </MessageAction>
          <MessageAction
            label="Reply to this message"
            onClick={() =>
              useComposeUi
                .getState()
                .openCompose(replyIntent(message.id, "single", message.thread_id), "inline")
            }
          >
            <Reply className="size-3.5 text-muted-foreground" />
          </MessageAction>
          <MessageMenu
            message={message}
            onShowHeaders={onShowHeaders}
            appearance={view === "formatted" && body?.text_html ? appearance : undefined}
          />
        </span>
      </header>

      <div className="px-5 pb-6">
        <CodeCard messageId={message.id} date={message.date} />
        <ParcelCard messageId={message.id} />
        {calendar ? <InviteCard messageId={message.id} metadata={calendar} /> : null}
        <MessageContent
          message={message}
          body={body}
          view={view}
          showQuotes={showQuotes}
          showSignature={showSignature}
          remoteAllowed={remoteAllowedForThread}
          askQuote={askQuote}
          highlightLink={highlightLink}
          onAllowRemote={onAllowRemote}
          onShowFormatted={onShowFormatted}
          senderEmail={sender.email}
          theme={appearance.theme}
        />
        {attachments.length > 0 ? (
          <div className="mt-4">
            <div className="mb-2 text-xs font-semibold text-muted-foreground">
              {plural(attachments.length, "attachment")}
            </div>
            <div className={cn("grid gap-2", attachments.length > 1 && "@2xl:grid-cols-2")}>
              {attachments.map((attachment) => (
                <AttachmentActions
                  key={attachment.id ?? attachment.filename}
                  attachment={attachment}
                  messageId={body?.message_id}
                />
              ))}
            </div>
          </div>
        ) : null}
      </div>
    </section>
  );
});

interface EmailAppearance {
  theme: EmailHtmlTheme;
  messageOverride: EmailHtmlTheme | null;
  senderEmail: string | null;
  hasSenderOverride: boolean;
  choose: (theme: EmailHtmlTheme | null) => void;
  remember: (theme: ExplicitEmailHtmlTheme) => void;
  resetSender: () => void;
}

function useEmailAppearance(senderEmail: string | null): EmailAppearance {
  const standard = useUiPrefs((s) => s.emailHtmlTheme);
  const overrides = useUiPrefs((s) => s.emailHtmlSenderOverrides);
  const setForSender = useUiPrefs((s) => s.setEmailHtmlThemeForSender);
  const forgetForSender = useUiPrefs((s) => s.forgetEmailHtmlThemeForSender);
  const [messageOverride, setMessageOverride] = useState<EmailHtmlTheme | null>(null);
  const senderTheme = emailHtmlThemeForSender(overrides, senderEmail);
  return {
    theme: messageOverride ?? senderTheme ?? standard,
    messageOverride,
    senderEmail,
    hasSenderOverride: senderTheme !== undefined,
    choose: setMessageOverride,
    remember: (theme) => {
      if (!senderEmail) return;
      setForSender(senderEmail, theme);
      setMessageOverride(null);
    },
    resetSender: () => {
      if (!senderEmail) return;
      forgetForSender(senderEmail);
      setMessageOverride(null);
    },
  };
}

export function MessageContent({
  message,
  body,
  view,
  showQuotes,
  showSignature,
  remoteAllowed,
  askQuote,
  highlightLink,
  onAllowRemote,
  onShowFormatted,
  senderEmail,
  theme,
}: {
  message: MessageRowView;
  body?: MessageBodyView;
  view: ReaderView;
  showQuotes: boolean;
  showSignature: boolean;
  remoteAllowed: boolean;
  askQuote?: string;
  highlightLink?: string;
  onAllowRemote: () => void;
  onShowFormatted: () => void;
  senderEmail: string | null;
  theme?: EmailHtmlTheme;
}) {
  const standardTheme = useEmailAppearance(senderEmail).theme;
  const trustedSenders = useUiPrefs((s) => s.remoteImageSenders);
  const allowSender = useUiPrefs((s) => s.allowRemoteImagesFrom);
  const [showHtmlQuote, setShowHtmlQuote] = useState(false);
  const html = useInlineImages(body?.message_id, body?.text_html ?? null);
  const parts = useMemo(
    () => (html ? splitHtmlQuote(html, { keepSignature: showSignature }) : null),
    [html, showSignature],
  );
  const senderTrusted = senderEmail ? trustedSenders.includes(senderEmail.toLowerCase()) : false;
  const allowRemote = remoteAllowed || senderTrusted;

  if (!body) {
    return (
      <p className="text-sm italic text-muted-foreground">
        {message.snippet || "Loading message…"}
      </p>
    );
  }

  const privacy = html ? (
    <PrivacyLine
      html={html}
      imagesAllowed={allowRemote}
      onShowImages={() => {
        onAllowRemote();
        onShowFormatted();
      }}
      senderEmail={senderEmail}
      onAlwaysAllowSender={allowSender}
    />
  ) : null;

  const text =
    view === "plain"
      ? (body.text_plain ?? body.reader_text ?? "")
      : (body.reader_text ?? body.text_plain ?? "");
  const readable = (
    <MessageText
      text={text}
      showQuotes={showQuotes}
      showSignature={showSignature}
      plain={view === "plain"}
      highlight={askQuote}
      highlightLink={highlightLink}
    />
  );

  if (view === "formatted" && html && parts) {
    const expandedQuote = showQuotes || showHtmlQuote;
    const rendered = expandedQuote ? html : parts.main;
    return (
      <div>
        {privacy}
        <HtmlMessage
          html={rendered}
          allowRemoteImages={allowRemote}
          theme={theme ?? standardTheme}
          highlight={askQuote}
          highlightLink={highlightLink}
          onInteract={() => useMailboxPane.getState().setActivePane("reader")}
          textInstead={
            text.trim() ? (
              readable
            ) : (
              <p className="text-sm text-muted-foreground">
                The formatted view didn't load. Reload the page to see this message.
              </p>
            )
          }
        />
        {parts.hasQuote && !showQuotes ? (
          <button
            type="button"
            onClick={() => setShowHtmlQuote((value) => !value)}
            className="mt-2 inline-flex items-center gap-1.5 rounded-md border border-border bg-muted/50 px-2 py-0.5 text-xs tabular-nums text-muted-foreground hover:border-border-strong hover:text-foreground"
          >
            <MoreHorizontal className="size-3.5" />
            {showHtmlQuote ? "Hide quoted text" : "Show quoted text"}
          </button>
        ) : null}
      </div>
    );
  }

  if (!text.trim()) {
    return html ? (
      <p className="text-sm text-muted-foreground">
        This message has no text version. Press <span className="tabular-nums">H</span> for the
        formatted view.
      </p>
    ) : (
      <p className="text-sm italic text-muted-foreground">No readable body.</p>
    );
  }
  return (
    <>
      {privacy}
      {readable}
    </>
  );
}

function EmailAppearanceItems({ appearance }: { appearance: EmailAppearance }) {
  const { messageOverride, senderEmail, hasSenderOverride } = appearance;
  return (
    <>
      <DropdownMenuSeparator />
      <DropdownMenuLabel>Email colours</DropdownMenuLabel>
      <DropdownMenuRadioGroup
        value={messageOverride ?? "inherit"}
        onValueChange={(value) => {
          if (value === "inherit") appearance.choose(null);
          else if (value === "auto" || value === "dark" || value === "original")
            appearance.choose(value);
        }}
      >
        <DropdownMenuRadioItem value="inherit">Usual</DropdownMenuRadioItem>
        <DropdownMenuRadioItem value="auto">Match the app</DropdownMenuRadioItem>
        <DropdownMenuRadioItem value="original">As sent</DropdownMenuRadioItem>
        <DropdownMenuRadioItem value="dark">Dark</DropdownMenuRadioItem>
      </DropdownMenuRadioGroup>
      {senderEmail ? (
        <>
          <DropdownMenuSeparator />
          <DropdownMenuItem onSelect={() => appearance.remember("original")}>
            Always as sent for this sender
          </DropdownMenuItem>
          <DropdownMenuItem onSelect={() => appearance.remember("dark")}>
            Always dark for this sender
          </DropdownMenuItem>
          {hasSenderOverride ? (
            <DropdownMenuItem onSelect={appearance.resetSender}>
              Forget this sender's setting
            </DropdownMenuItem>
          ) : null}
        </>
      ) : null}
    </>
  );
}

function Recipients({
  to,
  cc,
  bcc,
}: {
  to?: AddressView[];
  cc?: AddressView[];
  bcc?: AddressView[];
}) {
  const [open, setOpen] = useState(false);
  const all = [...(to ?? []), ...(cc ?? [])];
  const summary =
    all.length === 0 ? "undisclosed recipients" : all.slice(0, 3).map(shortName).join(", ");
  const more = all.length > 3 ? ` and ${all.length - 3} more` : "";
  return (
    <span className="type-meta block text-text-2">
      <button
        type="button"
        aria-expanded={open}
        onClick={() => setOpen((value) => !value)}
        className="inline-flex min-h-6 items-center gap-0.5 text-left hover:text-foreground"
      >
        to {summary}
        {more}
        <ChevronDown className={cn("size-3 transition-transform", open && "rotate-180")} />
      </button>
      {open ? (
        <span className="mt-1 grid grid-cols-[3rem_1fr] gap-x-2 gap-y-0.5 text-xs tabular-nums">
          <AddressRow label="to" list={to} />
          <AddressRow label="cc" list={cc} />
          <AddressRow label="bcc" list={bcc} />
        </span>
      ) : null}
    </span>
  );
}

function AddressRow({ label, list }: { label: string; list?: AddressView[] }) {
  if (!list || list.length === 0) return null;
  return (
    <>
      <span className="text-muted-foreground">{label}</span>
      <span className="break-all">
        {list.map((a) => (a.name ? `${a.name} <${a.email}>` : a.email)).join(", ")}
      </span>
    </>
  );
}

function shortName(address: AddressView): string {
  return address.name?.trim() || address.email;
}

function MessageAction({
  label,
  onClick,
  children,
}: {
  label: string;
  onClick: () => void;
  children: ReactNode;
}) {
  return (
    <Tooltip>
      <TooltipTrigger asChild>
        <Button variant="ghost" size="icon-xs" aria-label={label} onClick={onClick}>
          {children}
        </Button>
      </TooltipTrigger>
      <TooltipContent>{label}</TooltipContent>
    </Tooltip>
  );
}

function MessageMenu({
  message,
  onShowHeaders,
  appearance,
}: {
  message: MessageRowView;
  onShowHeaders: () => void;
  appearance?: EmailAppearance;
}) {
  const open = (mode: "single" | "all" | "forward") =>
    useComposeUi.getState().openCompose(replyIntent(message.id, mode, message.thread_id), "inline");
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <Button
          variant="ghost"
          size="icon-xs"
          className="pointer-coarse:size-11"
          aria-label="More for this message"
        >
          <MoreHorizontal className="size-3.5 text-muted-foreground" />
        </Button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end" className="w-60">
        <DropdownMenuItem onSelect={() => open("single")}>
          <Reply className="size-3.5" /> Reply
        </DropdownMenuItem>
        <DropdownMenuItem onSelect={() => open("all")}>
          <ReplyAll className="size-3.5" /> Reply all
        </DropdownMenuItem>
        <DropdownMenuItem onSelect={() => open("forward")}>
          <Forward className="size-3.5" /> Forward
        </DropdownMenuItem>
        <DropdownMenuSeparator />
        <DropdownMenuItem
          onSelect={() =>
            void performMailAction(message.unread ? "read" : "unread", [message.id], {
              name: rowName(message),
            })
          }
        >
          Mark {message.unread ? "read" : "unread"} from here
        </DropdownMenuItem>
        <DropdownMenuItem onSelect={onShowHeaders}>Raw headers</DropdownMenuItem>
        {appearance ? <EmailAppearanceItems appearance={appearance} /> : null}
      </DropdownMenuContent>
    </DropdownMenu>
  );
}
