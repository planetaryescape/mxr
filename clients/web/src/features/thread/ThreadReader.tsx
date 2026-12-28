import { targetName } from "@/features/mail-actions/undoNotice";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useEffect, useEffectEvent, useLayoutEffect, useMemo, useRef, useState } from "react";
import { toast } from "sonner";

import { ModeFrame } from "@/components/ModeFrame";
import { replyIntent, useComposeUi } from "@/features/compose/composeUiStore";
import { openMailDialog } from "@/features/mail-actions/mailDialogStore";
import { performMailAction } from "@/features/mail-actions/mailMutations";
import { createMailVerbs } from "@/features/mail-actions/mailVerbs";
import { llmPolicyKey, useLlmStatus } from "@/features/llm/useLlmStatus";
import { usePendingMailOps, useProjectedMessages } from "@/features/mail-actions/pendingMailOps";
import { targetFromThread } from "@/features/mail-actions/target";
import { fetchThread, resolveCommitment, THREAD_PAGE_SIZE } from "@/features/mailbox/api";
import { answerPendingSenderAsk, openMovePicker } from "@/features/arrivals/moves";
import { WhyHereLine } from "@/features/places/WhyHereLine";
import { useReaderNav } from "@/features/mailbox/readerNav";
import type { ThreadResponse } from "@/features/mailbox/types";
import { showResolvedToast } from "@/features/promises/resolvedToast";
import { SINGLE_PANE_QUERY, useMediaQuery } from "@/hooks/useMediaQuery";
import { useRouteStillShows } from "@/hooks/useAdvanceOnRemoval";
import { letterIsOpen } from "@/hooks/useStayOpen";
import { useShortcutScope } from "@/hooks/useShortcutScope";
import { getRuntimeNavigate } from "@/lib/actions/runtime";
import { useScopeController } from "@/lib/keys/controllers";
import { useMailboxPane } from "@/state/mailboxPaneStore";
import { useUiPrefs, type ReaderView } from "@/state/uiPrefsStore";

import {
  fetchThreadGist,
  threadContextKey,
  threadContextQuery,
  threadGistKey,
  threadGistQuery,
} from "./context/api";
import { ASK_MARK_ATTRIBUTE } from "./context/askQuote";
import { LINK_MARK_ATTRIBUTE, type LinkHighlight } from "./linkHighlight";
import { ContextBlock, ContextChip, hasContextDetails } from "./context/ContextBlock";
import { isLongThread } from "./context/longThread";
import { firstName } from "./context/contextFormat";
import { HeadersDialog } from "./HeadersDialog";
import { loadMessageBody } from "./HtmlMessage";
import { MessageCard } from "./MessageCard";
import { OtherAccountLine } from "./OtherAccountLine";
import { initialExpanded, initialLanding } from "./threadExpansion";
import { ThreadHeader } from "./ThreadHeader";
import { ReplyField } from "./ReplyField";
import { ThreadSummaryAccordion, ThreadSummaryLoading } from "./ThreadInsights";
import { NO_NEXT, useThreadSiblings } from "./useThreadSiblings";
import { useThreadSummary } from "./useThreadSummary";

const LANDING_MARGIN_PX = 160;

export function ThreadReader({
  data,
  focusMessageId,
  linkHighlight,
}: {
  data: ThreadResponse;
  focusMessageId?: string;
  linkHighlight?: LinkHighlight;
}) {
  const nav = useReaderNav();
  const scrollRef = useRef<HTMLDivElement>(null);
  const cardRefs = useRef(new Map<string, HTMLElement>());
  const activePane = useMailboxPane((s) => s.activePane);
  const setActivePane = useMailboxPane((s) => s.setActivePane);
  const readerLayout = useUiPrefs((s) => s.readerLayout);
  const setReaderLayout = useUiPrefs((s) => s.setReaderLayout);
  const defaultView = useUiPrefs((s) => s.readerView);
  const setDefaultView = useUiPrefs((s) => s.setReaderView);
  const [olderPages, setOlderPages] = useState<ThreadResponse[]>([]);
  const [newerPages, setNewerPages] = useState<ThreadResponse[]>([]);
  const [loadingEarlier, setLoadingEarlier] = useState(false);
  const [loadingLater, setLoadingLater] = useState(false);
  const loadedMessages = useMemo(() => {
    const seen = new Set<string>();
    return [
      ...[...olderPages].toReversed().flatMap((page) => page.messages),
      ...data.messages,
      ...newerPages.flatMap((page) => page.messages),
    ].filter((message) => {
      if (seen.has(message.id)) return false;
      seen.add(message.id);
      return true;
    });
  }, [data.messages, olderPages, newerPages]);
  const messages = useProjectedMessages(loadedMessages);
  const bodies = useMemo(() => {
    const merged = new Map<string, ThreadResponse["bodies"][number]>();
    for (const page of [...olderPages, data, ...newerPages]) {
      for (const body of page.bodies) merged.set(body.message_id, body);
    }
    return merged;
  }, [data, olderPages, newerPages]);

  const oldestPage = olderPages.at(-1) ?? data;
  const newestPage = newerPages.at(-1) ?? data;
  const hasEarlier = oldestPage.has_earlier ?? false;
  const hasLater = newestPage.has_later ?? false;
  const totalMessages = data.total_messages ?? data.thread.message_count;
  const prependAnchor = useRef<{ height: number; top: number } | null>(null);

  const [view, setView] = useState<ReaderView>(defaultView);
  const [showQuotes, setShowQuotes] = useState(false);
  const [showSignature, setShowSignature] = useState(false);
  const [remoteAllowed, setRemoteAllowed] = useState(false);
  const [headersFor, setHeadersFor] = useState<string | null>(null);
  const [landing] = useState(() => initialLanding(data, focusMessageId));
  const [expanded, setExpanded] = useState<Set<string>>(landing.expanded);
  const [focusIndex, setFocusIndex] = useState(landing.focusIndex);
  const { summary, setSummary, summarize } = useThreadSummary(data);
  const llm = useLlmStatus();

  const readerFocused = activePane === "reader";
  const singlePane = useMediaQuery(SINGLE_PANE_QUERY);
  const listHidden = singlePane || readerLayout === "full";
  useShortcutScope("reader", readerFocused);

  useEffect(() => {
    if (landing.cited) setActivePane("reader");
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  useEffect(() => {
    if (!readerFocused) return;
    const active = document.activeElement;
    if (
      active &&
      active !== document.body &&
      active.closest("input, textarea, [contenteditable=true], [role=dialog]")
    )
      return;
    scrollRef.current?.focus({ preventScroll: true });
  }, [readerFocused]);

  useEffect(() => {
    const target = messages[focusIndex];
    const node = target ? cardRefs.current.get(target.id) : undefined;
    const container = scrollRef.current;
    if (!node || !container || focusIndex === 0) return;
    const foldTop = container.getBoundingClientRect().bottom - LANDING_MARGIN_PX;
    if (node.getBoundingClientRect().top > foldTop) node.scrollIntoView({ block: "start" });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const target = () => targetFromThread(data, messages);
  const getThreadMessageIds = useEffectEvent(() => target().messageIds);
  const autoReadSettled = useRef(false);
  const archivePending = useRef<string | null>(null);
  const routeStillShows = useRouteStillShows();
  useEffect(() => {
    if (autoReadSettled.current) return;
    const unread = messages.filter((message) => message.unread).map((message) => message.id);
    const settleAutoRead = () => {
      autoReadSettled.current = true;
      unsubscribe();
    };
    const cancelForReadStateChange = () => {
      const { ops } = usePendingMailOps.getState();
      const threadMessageIds = getThreadMessageIds();
      if (
        ops.some(
          ({ action, messageIds }) =>
            (action === "read" || action === "unread" || action === "read-and-archive") &&
            threadMessageIds.some((id) => messageIds.has(id)),
        )
      ) {
        settleAutoRead();
      }
    };
    const unsubscribe = usePendingMailOps.subscribe(cancelForReadStateChange);
    cancelForReadStateChange();
    if (autoReadSettled.current || unread.length === 0) return unsubscribe;
    const handle = window.setTimeout(
      () => {
        if (autoReadSettled.current) return;
        settleAutoRead();
        void performMailAction("read", unread, { silent: true });
      },
      readerFocused ? 600 : 2000,
    );
    return () => {
      window.clearTimeout(handle);
      unsubscribe();
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [data.thread.id, readerFocused]);

  const threadId = data.thread.id;
  const loadEarlier = async () => {
    const before = oldestPage.earlier_before;
    if (!before || loadingEarlier) return;
    setLoadingEarlier(true);
    prependAnchor.current = scrollRef.current
      ? {
          height: scrollRef.current.scrollHeight,
          top: scrollRef.current.scrollTop,
        }
      : null;
    try {
      const page = await fetchThread(threadId, {
        before,
        limit: THREAD_PAGE_SIZE,
      });
      setFocusIndex((index) => index + page.messages.length);
      setOlderPages((pages) => [...pages, page]);
    } catch (error) {
      prependAnchor.current = null;
      toast.error("Couldn't load earlier messages", {
        description: error instanceof Error ? error.message : String(error),
      });
    } finally {
      setLoadingEarlier(false);
    }
  };
  const loadLater = async () => {
    const after = newestPage.later_after;
    if (!after || loadingLater) return;
    setLoadingLater(true);
    try {
      const page = await fetchThread(threadId, {
        after,
        limit: THREAD_PAGE_SIZE,
      });
      setNewerPages((pages) => [...pages, page]);
    } catch (error) {
      toast.error("Couldn't load newer messages", {
        description: error instanceof Error ? error.message : String(error),
      });
    } finally {
      setLoadingLater(false);
    }
  };
  useLayoutEffect(() => {
    const anchor = prependAnchor.current;
    const container = scrollRef.current;
    if (!anchor || !container) return;
    prependAnchor.current = null;
    requestAnimationFrame(() => {
      container.scrollTop = anchor.top + (container.scrollHeight - anchor.height);
    });
  }, [olderPages]);
  const queryClient = useQueryClient();
  const context = useQuery(threadContextQuery(threadId));
  const [inlineContextAtMount] = useState(() => hasContextDetails(context.data));
  const policy = llmPolicyKey(llm.data?.status);
  const gist = useQuery({
    ...threadGistQuery(threadId, policy),
    enabled: llm.enabled,
  });
  const longThread = useMemo(() => isLongThread(data), [data]);
  const resolve = useMutation({
    mutationFn: resolveCommitment,
    onSuccess: (_result, commitmentId) => {
      void queryClient.invalidateQueries({
        queryKey: threadContextKey(threadId),
      });
      showResolvedToast("Promise marked done", commitmentId, () =>
        queryClient.invalidateQueries({ queryKey: threadContextKey(threadId) }),
      );
    },
    onError: (error) => toast.error("Couldn't mark it done", { description: error.message }),
  });
  const askQuote = gist.data?.status === "ready" ? (gist.data.ask?.quote ?? null) : null;

  const link = linkHighlight ?? null;
  const linkMessageId = link
    ? messages.some((message) => message.id === link.messageId)
      ? link.messageId
      : messages.at(-1)?.id
    : undefined;
  useEffect(() => {
    if (!linkMessageId) return;
    setExpanded((current) =>
      current.has(linkMessageId) ? current : new Set(current).add(linkMessageId),
    );
    const reveal = () => scrollToMark(linkMessageId, `[${LINK_MARK_ATTRIBUTE}]`, "auto");
    const timers = [
      window.setTimeout(reveal, 150),
      window.setTimeout(() => {
        if (!reveal() && view === "formatted") setView("reader");
      }, 600),
      window.setTimeout(reveal, 900),
    ];
    return () => timers.forEach((timer) => window.clearTimeout(timer));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [linkMessageId]);

  const pendingReveal = useRef(false);
  const scrollToMark = (
    messageId: string,
    selector: string,
    behavior: ScrollBehavior = "smooth",
  ): boolean => {
    const card = cardRefs.current.get(messageId);
    const container = scrollRef.current;
    if (!card || !container) return false;
    const inPage = card.querySelector<HTMLElement>(selector);
    if (inPage) {
      inPage.scrollIntoView({ block: "center", behavior });
      return true;
    }
    const frame = card.querySelector("iframe");
    const inFrame = frame?.contentDocument?.querySelector<HTMLElement>(selector);
    if (!frame || !inFrame) return false;
    const top =
      frame.getBoundingClientRect().top +
      inFrame.getBoundingClientRect().top -
      container.getBoundingClientRect().top;
    container.scrollBy({ top: top - container.clientHeight / 3, behavior });
    return true;
  };
  const scrollToAskMark = (): boolean =>
    askQuote ? scrollToMark(askQuote.message_id, `[${ASK_MARK_ATTRIBUTE}]`) : false;
  const revealAsk = () => {
    if (!askQuote) return;
    const index = messages.findIndex((message) => message.id === askQuote.message_id);
    if (index < 0) return;
    setFocusIndex(index);
    setExpanded((current) => new Set(current).add(askQuote.message_id));
    requestAnimationFrame(() =>
      requestAnimationFrame(() => {
        if (scrollToAskMark() || view === "reader") return;
        pendingReveal.current = true;
        setView("reader");
      }),
    );
  };
  useEffect(() => {
    if (!pendingReveal.current) return;
    pendingReveal.current = false;
    requestAnimationFrame(() => scrollToAskMark());
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [view]);
  const { position, step, leave } = useThreadSiblings(data.thread.id, nav);

  const archiveAndAdvance = (
    direction: 1 | -1,
    run: () => ReturnType<typeof performMailAction> = () =>
      performMailAction("archive", target().messageIds, { name: targetName(target()) }),
  ) => {
    const { id } = data.thread;
    if (archivePending.current === id) return;
    archivePending.current = id;
    const stillListed = () => nav?.isListed?.(id) ?? true;
    const wasListed = stillListed();
    const release = nav?.expectRemoval?.(id, direction);
    const goOn = window.setTimeout(() => {
      if (!wasListed || !stillListed() || letterIsOpen() || !routeStillShows(id)) return;
      release?.(true);
      leave(direction);
    });
    void run()
      .then((outcome) => {
        window.clearTimeout(goOn);
        const changed = outcome.ok || (outcome.response?.result?.succeeded ?? 0) > 0;
        release?.(changed);
        const done = outcome.ok && (stillListed() || !wasListed);
        if (done && !letterIsOpen() && routeStillShows(id)) leave(direction);
      })
      .finally(() => {
        if (archivePending.current === id) archivePending.current = null;
      });
  };
  const verbs = createMailVerbs({
    getTarget: target,
    composeSurface: () => "inline",
    afterLeave: () => leave(1),
    afterArchive: (run) => archiveAndAdvance(1, run),
    intercept: nav?.intercept,
  });

  const scrollBy = (amount: number) =>
    scrollRef.current?.scrollBy({ top: amount, behavior: "smooth" });
  const page = () => (scrollRef.current?.clientHeight ?? 600) * 0.85;
  const focusMessage = (index: number) => {
    const clamped = Math.max(0, Math.min(messages.length - 1, index));
    const message = messages[clamped];
    if (!message) return;
    setFocusIndex(clamped);
    setExpanded((current) => new Set(current).add(message.id));
    requestAnimationFrame(() =>
      cardRefs.current.get(message.id)?.scrollIntoView({ block: "nearest", behavior: "smooth" }),
    );
  };
  const setViewAndRemember = (next: ReaderView) => {
    const value = view === next && next !== "formatted" ? "formatted" : next;
    setView(value);
    setDefaultView(value);
  };

  useScopeController("reader", {
    ...verbs,
    scrollDown: () => scrollBy(80),
    scrollUp: () => scrollBy(-80),
    pageDown: () => scrollBy(page()),
    pageUp: () => scrollBy(-page()),
    top: () => scrollRef.current?.scrollTo({ top: 0, behavior: "smooth" }),
    bottom: () =>
      scrollRef.current?.scrollTo({
        top: scrollRef.current.scrollHeight,
        behavior: "smooth",
      }),
    nextMessage: () => focusMessage(focusIndex + 1),
    prevMessage: () => focusMessage(focusIndex - 1),
    toggleMessage: () => {
      const message = messages[focusIndex];
      if (!message) return;
      setExpanded((current) => {
        const next = new Set(current);
        if (next.has(message.id)) next.delete(message.id);
        else next.add(message.id);
        return next;
      });
    },
    expandAll: () =>
      setExpanded((current) =>
        current.size === messages.length
          ? initialExpanded(data)
          : new Set(messages.map((message) => message.id)),
      ),
    nextThread: () => {
      if (!step(1)) toast.info(NO_NEXT);
    },
    prevThread: () => {
      if (!step(-1)) toast.info("That was the first conversation");
    },
    archiveNext: () => {
      archiveAndAdvance(1);
    },
    archivePrev: () => {
      archiveAndAdvance(-1);
    },
    focusList: () => (listHidden ? nav?.close() : setActivePane("mailbox")),
    moveSender: () => {
      if (answerPendingSenderAsk()) return;
      const newestMessage = messages.at(-1);
      if (newestMessage) {
        openMovePicker(
          {
            messageId: newestMessage.id,
            label: newestMessage.subject || data.thread.subject || "(no subject)",
            senderLabel: newestMessage.sender || undefined,
          },
          true,
        );
      }
    },
    close: () => nav?.close(),
    viewReader: () => setViewAndRemember(view === "reader" ? "plain" : "reader"),
    viewHtml: () => setViewAndRemember(view === "formatted" ? "plain" : "formatted"),
    viewPlain: () => setViewAndRemember("plain"),
    toggleRemote: () => setRemoteAllowed((value) => !value),
    toggleSignature: () => setShowSignature((value) => !value),
    toggleQuotes: () => setShowQuotes((value) => !value),
    headers: () => {
      const message = messages[focusIndex] ?? messages.at(-1);
      if (message) setHeadersFor(message.id);
    },
    openOriginal: async () => {
      const message = messages[focusIndex] ?? messages.at(-1);
      const body = message ? bodies.get(message.id) : undefined;
      const html = body?.text_html;
      const doc = html
        ? (await loadMessageBody()).standaloneHtmlDocument(html, remoteAllowed)
        : `<!doctype html><meta charset="utf-8"><meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'"><pre style="white-space:pre-wrap;font:14px/1.5 ui-monospace,monospace;padding:24px">${escapeHtml(body?.text_plain ?? body?.reader_text ?? "")}</pre>`;
      const url = URL.createObjectURL(new Blob([doc], { type: "text/html" }));
      window.open(url, "_blank", "noopener,noreferrer");
      setTimeout(() => URL.revokeObjectURL(url), 60_000);
    },
    summarize: () => {
      if (llm.isSuccess && !llm.enabled) {
        toast.info("Summaries need a language model", {
          description: "Add one under Settings, then try again.",
          action: {
            label: "Set up",
            onClick: () => getRuntimeNavigate().navigate("/settings/llm"),
          },
        });
        return;
      }
      summarize.mutate();
    },
    fullscreen: () => setReaderLayout(readerLayout === "full" ? "split" : "full"),
    draftAssist: () => {
      const primary = target().primary;
      if (!primary) return;
      if (llm.isSuccess && !llm.enabled) {
        toast.info("Drafting needs a language model", {
          description: "Add one under Settings, then try again.",
          action: {
            label: "Set up",
            onClick: () => getRuntimeNavigate().navigate("/settings/llm"),
          },
        });
        return;
      }
      useComposeUi
        .getState()
        .openCompose(
          { ...replyIntent(primary.id, "single", threadId), openAssist: true },
          "inline",
        );
    },
    ...(nav?.queueLabel
      ? {
          route: () =>
            openMailDialog({
              kind: "move",
              target: target(),
              route: { fromQueueLabel: nav.queueLabel! },
              onDone: () => leave(1),
            }),
        }
      : {}),
  });

  const labels = useMemo(() => {
    const seen = new Map<string, NonNullable<(typeof messages)[number]["labels"]>[number]>();
    for (const message of messages)
      for (const label of message.labels ?? [])
        if (label.kind !== "system") seen.set(label.id, label);
    return [...seen.values()];
  }, [messages]);
  const inInbox = messages.some((message) =>
    message.labels?.some((label) => label.name.toUpperCase() === "INBOX"),
  );
  const [seen, setSeen] = useState({ id: data.thread.id, inInbox });
  if (seen.id !== data.thread.id || (inInbox && !seen.inInbox))
    setSeen({ id: data.thread.id, inInbox });
  const newest = messages.at(-1);
  const recipients = (newest?.to?.length ?? 0) + (newest?.cc?.length ?? 0);
  const canReplyAll = recipients > 1 || data.thread.participants.length > 2;
  const hasAttachments = [...bodies.values()].some((body) =>
    (body.attachments ?? []).some((attachment) => !attachment.content_id),
  );

  return (
    <article
      aria-label={`Conversation: ${data.thread.subject || "no subject"}`}
      data-thread-id={data.thread.id}
      tabIndex={-1}
      className="@container flex min-h-0 min-w-0 flex-1 flex-col bg-background outline-none"
      data-active-pane={readerFocused ? "true" : undefined}
      onMouseDown={() => setActivePane("reader")}
    >
      <ThreadHeader
        data={data}
        labels={labels}
        leftInbox={seen.inInbox && !inInbox}
        starred={messages.some((message) => message.starred)}
        canReplyAll={canReplyAll}
        hasAttachments={hasAttachments}
        view={view}
        full={readerLayout === "full"}
        position={position}
        contextChip={
          !inlineContextAtMount && context.data ? (
            <ContextChip
              context={context.data}
              onResolvePromise={(id) => resolve.mutate(id)}
              resolving={resolve.isPending}
            />
          ) : null
        }
      />
      <OtherAccountLine accountId={data.thread.account_id} />
      <div
        ref={scrollRef}
        tabIndex={-1}
        data-testid="thread-scroll"
        style={{ overflowAnchor: "none" }}
        className="min-h-0 flex-1 overflow-y-auto outline-none"
        onFocus={() => setActivePane("reader")}
      >
        <ModeFrame width="reader" className="pb-24">
          <ContextBlock
            context={inlineContextAtMount ? context.data : undefined}
            gist={{
              reserved: llm.enabled && longThread,
              data: gist.data,
              loading: gist.isFetching && !gist.data,
              error: gist.error?.message ?? null,
              retry: () =>
                void queryClient.fetchQuery({
                  queryKey: threadGistKey(threadId, policy),
                  queryFn: () => fetchThreadGist(threadId, true),
                  staleTime: 0,
                }),
            }}
            onRevealAsk={revealAsk}
            onResolvePromise={(id) => resolve.mutate(id)}
            resolving={resolve.isPending}
          />
          {link ? (
            <p
              data-testid="todo-link-note"
              className="type-body mx-5 mt-4 rounded-lg bg-card px-3.5 py-2.5 text-text-1"
            >
              From Todos: {link.title}. The link it is about is marked below
              {link.domain ? `, and goes to ${link.domain}` : ""}. Check it before you follow it.
            </p>
          ) : null}
          {summary || summarize.isPending ? (
            <div className="px-5 pt-4">
              {summary ? (
                <ThreadSummaryAccordion
                  summary={summary}
                  expanded
                  onExpandedChange={() => setSummary(null)}
                />
              ) : (
                <ThreadSummaryLoading />
              )}
            </div>
          ) : null}
          {hasEarlier ? (
            <div className="px-5 pt-4">
              <button
                type="button"
                data-testid="thread-load-earlier"
                className="w-full rounded-md border border-border px-3 py-2 text-sm text-muted-foreground hover:bg-surface-2 disabled:opacity-60"
                disabled={loadingEarlier}
                onClick={() => void loadEarlier()}
              >
                {loadingEarlier
                  ? "Loading earlier messages…"
                  : `Load earlier messages (${messages.length} of ${totalMessages})`}
              </button>
            </div>
          ) : null}
          {messages.map((message, index) => (
            <MessageCard
              key={message.id}
              ref={(node) => {
                if (node) cardRefs.current.set(message.id, node);
                else cardRefs.current.delete(message.id);
              }}
              message={message}
              body={bodies.get(message.id)}
              expanded={expanded.has(message.id)}
              focused={readerFocused && messages.length > 1 && index === focusIndex}
              view={view}
              showQuotes={showQuotes}
              showSignature={showSignature}
              remoteAllowedForThread={remoteAllowed}
              askQuote={askQuote?.message_id === message.id ? askQuote.text : undefined}
              highlightLink={message.id === linkMessageId ? link?.url : undefined}
              onToggle={() => {
                setFocusIndex(index);
                setExpanded((current) => {
                  const next = new Set(current);
                  if (next.has(message.id)) next.delete(message.id);
                  else next.add(message.id);
                  return next;
                });
              }}
              onAllowRemote={() => setRemoteAllowed(true)}
              onShowFormatted={() => setView("formatted")}
              onShowHeaders={() => setHeadersFor(message.id)}
            />
          ))}
          {hasLater ? (
            <div className="px-5 pt-4">
              <button
                type="button"
                data-testid="thread-load-later"
                className="w-full rounded-md border border-border px-3 py-2 text-sm text-muted-foreground hover:bg-surface-2 disabled:opacity-60"
                disabled={loadingLater}
                onClick={() => void loadLater()}
              >
                {loadingLater ? "Loading newer messages…" : "Load newer messages"}
              </button>
            </div>
          ) : newest ? (
            <WhyHereLine
              messageId={newest.id}
              senderLabel={newest.sender || "this sender"}
              subject={newest.subject || data.thread.subject || undefined}
            />
          ) : null}
          <ReplyField
            name={context.data?.counterparty ? firstName(context.data.counterparty) : null}
            canReplyAll={canReplyAll}
            onDraftInVoice={
              llm.enabled
                ? () => {
                    const primary = target().primary;
                    if (!primary) return;
                    useComposeUi.getState().openCompose(
                      {
                        ...replyIntent(primary.id, "single", threadId),
                        openAssist: true,
                      },
                      "inline",
                    );
                  }
                : undefined
            }
          />
          {/* ComposeHost portals the inline reply composer here. */}
          <div
            id="inline-composer-slot"
            data-thread-id={threadId}
            className="px-5 pt-4 empty:hidden max-sm:pb-4"
          />
        </ModeFrame>
      </div>
      {headersFor ? (
        <HeadersDialog messageId={headersFor} onClose={() => setHeadersFor(null)} />
      ) : null}
    </article>
  );
}

function escapeHtml(value: string): string {
  return value.replace(/[&<>"']/g, (char) => `&#${char.charCodeAt(0)};`);
}
