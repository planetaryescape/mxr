import { useNavigate } from "@tanstack/react-router";
import { MessageSquareReply } from "lucide-react";
import { useEffect, useState, type ReactNode } from "react";

import { Button } from "@/components/ui/button";
import { ActionKey } from "@/components/ActionKey";
import { KeyChip } from "@/components/KeyChip";
import { PageFrame } from "@/components/PageFrame";
import { PageError } from "@/components/PageParts";
import { explainError } from "@/components/RequestError";
import { useComposeUi } from "@/features/compose/composeUiStore";
import { sayNoLetter } from "@/features/compose/noLetter";
import { markDeskDone } from "@/features/desk/deskDone";
import { openMailDialog } from "@/features/mail-actions/mailDialogStore";
import { targetFromThread } from "@/features/mail-actions/target";
import type { ThreadResponse } from "@/features/mailbox/types";
import { useReplaceSearch } from "@/hooks/useSearchParam";
import { useShortcutScope } from "@/hooks/useShortcutScope";
import { stripKeys } from "@/lib/actions/definition";
import { runPointerCommand } from "@/lib/actions/keyHints";
import { useLlmStatus } from "@/features/llm/useLlmStatus";
import { cn } from "@/lib/utils";
import { formatChord } from "@/lib/keys/chord";
import { useScopeController } from "@/lib/keys/controllers";
import { ownsKeyboard } from "@/lib/keys/dispatcher";
import { getActiveQueryClient } from "@/lib/queryClient";

import { usePageKeys } from "@/state/pageKeysStore";

import { FocusFinish } from "./FocusFinish";
import { FocusThread } from "./FocusThread";
import { focusReplyIntent, useFocusSession } from "./useFocusSession";

export function FocusRoute({ from, lane, at }: { from?: string; lane?: "owed"; at?: string }) {
  const navigate = useNavigate();
  const focus = useFocusSession(lane, at);
  const { current, progress } = focus;
  const replaceSearch = useReplaceSearch();
  const shownId = current?.threadId;
  useEffect(() => {
    if (shownId) replaceSearch({ at: shownId });
    else if (!focus.loading) replaceSearch({ at: undefined });
  }, [focus.loading, replaceSearch, shownId]);
  const replyKey = current ? focusReplyIntent(current).key : null;
  const replyOpen = useComposeUi(
    (s) => s.intent !== null && s.intent.key === replyKey && s.surface === "inline",
  );
  const [replyPane, setReplyPane] = useState<HTMLDivElement | null>(null);
  useShortcutScope("focus");
  const [wayOut, setWayOut] = useState<"Escape" | "Tab" | null>(null);
  const leaveLetter = replyOpen ? wayOut : null;
  const drafts = useLlmStatus().enabled;
  usePageKeys(
    !current
      ? []
      : leaveLetter
        ? ["focus.send"]
        : stripKeys("focus", drafts ? [] : ["focus.draft"]),
    leaveLetter ? { key: leaveLetter, label: "leave the text" } : null,
  );

  const leave = () => void navigate({ href: safeReturnPath(from) });
  const replyCommands = () => {
    const commands = useComposeUi.getState().commands;
    return commands && commands.intentKey === replyKey ? commands : null;
  };
  const snooze = () => {
    if (!current) return;
    const thread = getActiveQueryClient()?.getQueryData<ThreadResponse>([
      "thread",
      current.threadId,
    ]);
    if (!thread) return;
    const threadId = current.threadId;
    openMailDialog({
      kind: "snooze",
      target: targetFromThread(thread),
      onDone: () => focus.markHandled(threadId),
      onLater: () => focus.markHandled(threadId),
    });
  };
  const focusReply = () =>
    replyPane?.querySelector<HTMLElement>(".cm-content, .ProseMirror")?.focus();

  const skip = () => {
    if (replyOpen && !replyCommands()) return;
    focus.skip();
  };
  const done = () => {
    if (!current || (replyOpen && !replyCommands())) return;
    const threadId = current.threadId;
    focus.markHandled(threadId);
    void markDeskDone(
      [{ thread_id: threadId, ...(current.source === "owed" ? { lane: "owed" as const } : {}) }],
      { name: `${current.subject}, ${current.sender}`, onUndone: () => focus.restore(threadId) },
    ).then((ok) => {
      if (!ok) focus.restore(threadId);
    });
  };
  useEffect(() => {
    const dropRepeats = (event: KeyboardEvent) => {
      if (!event.repeat || ownsKeyboard(event.target)) return;
      if (event.key === "n" || event.key === "Tab") event.preventDefault();
    };
    window.addEventListener("keydown", dropRepeats, true);
    return () => window.removeEventListener("keydown", dropRepeats, true);
  }, []);

  useScopeController("focus", {
    send: () => replyCommands()?.send(),
    skip,
    done,
    snooze,
    remind: () => replyCommands()?.sendAndRemind(),
    draft: () => replyCommands()?.draftForMe(),
    reply: () => {
      if (replyOpen) focusReply();
      else if (current) focus.reopenReply();
      else sayNoLetter("single");
    },
    leave,
  });

  useEffect(() => {
    if (!replyPane) return;
    const onFocusIn = (event: FocusEvent) => {
      const vim = event.target instanceof Element && event.target.closest("[data-vim-keys]");
      setWayOut(ownsKeyboard(event.target) ? (vim ? "Tab" : "Escape") : null);
    };
    const onFocusOut = () => setWayOut(null);
    replyPane.addEventListener("focusin", onFocusIn);
    replyPane.addEventListener("focusout", onFocusOut);
    return () => {
      replyPane.removeEventListener("focusin", onFocusIn);
      replyPane.removeEventListener("focusout", onFocusOut);
    };
  }, [replyPane]);

  const failed = !focus.loading && !current && focus.error !== null;
  const finished = !focus.loading && !current && !failed;

  return (
    <div
      tabIndex={-1}
      data-mode-pane=""
      aria-label="Focus and reply"
      className="flex min-h-0 min-w-0 flex-1 flex-col bg-background outline-none"
    >
      <PageFrame
        width="full"
        title="Focus & reply"
        purpose={
          focus.gathering && current ? (
            <span role="status">Finding everyone else you owe…</span>
          ) : (
            "Answer the people you owe, one at a time."
          )
        }
        freshness={
          current ? (
            <span data-testid="focus-progress">
              <span className="text-text-1">{progress.left} left</span>
              {" · "}
              {current.sender}
            </span>
          ) : null
        }
        primary={
          <Button variant="outline" size="sm" onClick={leave}>
            Leave
          </Button>
        }
      />
      <div
        role="progressbar"
        aria-label="Replies done"
        aria-valuemin={0}
        aria-valuemax={progress.total}
        aria-valuenow={progress.done}
        className="h-0.5 shrink-0 bg-border/60"
      >
        <div
          data-testid="focus-progress-bar"
          className="h-full origin-left bg-primary transition-transform duration-base ease-out"
          style={{ transform: `scaleX(${progress.total ? progress.done / progress.total : 0})` }}
        />
      </div>

      {focus.error && current ? (
        <p className="px-5 py-2 text-xs text-destructive" role="status">
          Some of who you owe couldn't be loaded: {explainError(focus.error).heading}.{" "}
          <button type="button" className="underline" onClick={focus.refetch}>
            Try again
          </button>
        </p>
      ) : null}

      {failed ? (
        <div data-testid="focus-error">
          <PageError
            framed
            title="Couldn't load who you owe a reply"
            error={focus.error}
            onRetry={focus.refetch}
          />
        </div>
      ) : finished ? (
        <FocusFinish
          replied={progress.done}
          empty={progress.total === 0}
          deferred={focus.deferred}
          more={focus.more}
          others={focus.others}
          onRevisit={focus.revisit}
          onContinue={focus.refetch}
          onLeave={leave}
        />
      ) : (
        <div
          className={cn(
            "grid min-h-0 flex-1 md:grid-cols-2 md:grid-rows-1 md:overflow-hidden",
            replyOpen
              ? "grid-rows-[auto_auto] overflow-y-auto"
              : "grid-rows-[minmax(0,1fr)_auto] overflow-hidden",
          )}
        >
          <section
            aria-label="Conversation"
            className={cn("min-w-0 md:min-h-0 md:overflow-y-auto", !replyOpen && "overflow-y-auto")}
          >
            {current ? (
              <>
                <div className="px-5 pt-4">
                  <h2 className="type-heading text-balance text-text-1">
                    {current.subject || "(no subject)"}
                  </h2>
                  <p className="type-meta mt-0.5 text-text-3">{current.reason}</p>
                </div>
                <FocusThread key={current.threadId} threadId={current.threadId} />
              </>
            ) : (
              <div className="h-40 animate-pulse" aria-busy="true" />
            )}
          </section>
          <section
            aria-label="Your reply"
            className="flex min-w-0 flex-col border-t border-border md:min-h-0 md:overflow-y-auto md:border-l md:border-t-0"
          >
            <div ref={setReplyPane} className="flex min-h-0 flex-1 flex-col px-4 py-4">
              {/* ComposeHost portals the reply here, as it does in the reader.
                  In focus mode the reply takes the whole column. */}
              <div
                id="inline-composer-slot"
                data-thread-id={current?.threadId}
                className="flex min-h-[320px] flex-1 flex-col empty:hidden [&_[data-compose-surface]]:max-h-none [&_[data-compose-surface]]:flex-1"
              />
              {current && !replyOpen ? (
                <button
                  type="button"
                  onClick={focus.reopenReply}
                  className="flex w-full items-center gap-2 rounded-xl border border-border bg-surface/60 px-4 py-3 text-left text-sm text-muted-foreground hover:border-border-strong"
                >
                  <MessageSquareReply className="size-4" aria-hidden />
                  Reply to {current.sender}…
                </button>
              ) : null}
            </div>
            <FocusKeys
              disabled={!current}
              replying={replyOpen}
              leaveLetter={leaveLetter}
              run={(command) => runPointerCommand("focus", command)}
            />
          </section>
        </div>
      )}
    </div>
  );
}

const WITHOUT_A_REPLY: ReadonlySet<string> = new Set(["skip", "done", "snooze"]);

function FocusKeys({
  disabled,
  replying,
  leaveLetter,
  run,
}: {
  disabled: boolean;
  replying: boolean;
  leaveLetter: "Escape" | "Tab" | null;
  run: (command: "send" | "skip" | "done" | "snooze" | "remind" | "draft") => void;
}) {
  const keys = [
    ["send", "Send and next"],
    ["skip", "Skip"],
    ["done", "Done, no reply needed"],
    ["snooze", "Snooze"],
    ["remind", "Send, remind if no reply"],
    ["draft", "Draft in your voice"],
  ] as const;
  const llm = useLlmStatus();
  const offered = keys.filter(([command]) => command !== "draft" || llm.enabled);
  const onPage = offered.filter(([command]) => WITHOUT_A_REPLY.has(command));
  const onLetter = replying ? offered.filter(([command]) => !WITHOUT_A_REPLY.has(command)) : [];
  const show = ([command, label]: (typeof keys)[number]): ReactNode => (
    <button
      key={command}
      type="button"
      disabled={disabled}
      onMouseDown={(event) => event.preventDefault()}
      onClick={() => run(command)}
      className="inline-flex items-center gap-1.5 rounded-md px-2 py-1 text-2xs text-muted-foreground hover:bg-accent hover:text-foreground disabled:opacity-50"
    >
      <ActionKey id={`focus.${command}`} className="h-4 px-1" />
      {label}
    </button>
  );
  return (
    <div
      role="toolbar"
      aria-label="Move through the queue"
      className="flex shrink-0 flex-wrap items-center gap-x-1 gap-y-1 border-t border-border px-3 py-2"
    >
      {onLetter.map(show)}
      {leaveLetter ? (
        <span className="inline-flex items-center gap-1.5 px-2 text-2xs text-muted-foreground pointer-coarse:hidden">
          <KeyChip className="h-4 px-1">{formatChord(leaveLetter)}</KeyChip>
          then
        </span>
      ) : null}
      {onPage.map(show)}
    </div>
  );
}

export function safeReturnPath(from: string | undefined): string {
  if (!from || !from.startsWith("/") || from.startsWith("//") || from.startsWith("/focus")) {
    return "/m/inbox";
  }
  return from;
}
