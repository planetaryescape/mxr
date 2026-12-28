import { Tip } from "@/components/Tip";
import * as DialogPrimitive from "@radix-ui/react-dialog";
import { Maximize2, Minimize2, PictureInPicture2, X } from "lucide-react";
import { useEffect, useRef, useState, type KeyboardEvent as ReactKeyboardEvent } from "react";
import { createPortal } from "react-dom";
import { toast } from "sonner";

import { PageError } from "@/components/PageParts";
import { Button } from "@/components/ui/button";
import { overlayMotion, scrimMotion, sheetMotion } from "@/components/ui/motion";
import { refreshMessages } from "@/features/messages/api";
import { KEY_HINT_ID } from "@/lib/actions/keyHints";
import { focusActivePane } from "@/lib/keys/focusPane";
import { leaveLetter } from "@/lib/keys/letterFocus";
import { cn } from "@/lib/utils";
import { useModals } from "@/state/modalStore";
import { ComposeEditorPanel } from "./ComposeEditorPanel";
import { htmlDraftRefusal, HtmlDraftNotice } from "./HtmlDraftNotice";
import { useComposeUi, type ComposeSurface } from "./composeUiStore";
import { showStillSending } from "./SendCountdown";
import { formatComposeShortcut, isComposeActionChord } from "./session/composeShortcuts";
import { useTypedWhileOpening } from "./typedWhileOpening";
import { useComposeSession, type ComposeController, type ComposeIntent } from "./useComposeSession";

const SETTLE_MS = 5_000;
const EDITING_KEYS: ReadonlySet<string> = new Set(["Enter", "Backspace", "Delete"]);

export function ComposeHost() {
  const intent = useComposeUi((s) => s.intent);
  if (!intent) return null;
  return <ComposeHostInner key={intent.key} intent={intent} />;
}

function ComposeHostInner({ intent }: { intent: ComposeIntent }) {
  const surfaceTitle = intent.contextTitle
    ? `${intent.title} · ${intent.contextTitle}`
    : intent.title;
  const surface = useComposeUi((s) => s.surface);
  const setSurface = useComposeUi((s) => s.setSurface);
  const closeCompose = useComposeUi((s) => s.closeCompose);
  const [slot, setSlot] = useState<HTMLElement | null>(null);
  const [leftConversation, setLeftConversation] = useState(false);
  const [closing, setClosing] = useState(false);
  const ownerThreadRef = useRef<string | undefined>(intent.contextThreadId);

  const closeThisSession = () => {
    if (useComposeUi.getState().intent?.key === intent.key) closeCompose();
    if (intent.kind === "reply" || intent.kind === "reply_all") void refreshMessages();
    focusPaneIfNothingHasIt();
  };
  const controller = useComposeSession(intent, {
    onLeaving: (draftId, how) => {
      const typed = useTypedWhileOpening.getState().typed !== "";
      closeThisSession();
      const mayUndo = how === "sending" && showStillSending(draftId);
      useComposeUi.getState().loseExpected({ typed: typed || !mayUndo, mayUndo });
      if (mayUndo) return;
      toast.info(how === "sent" ? "That message was sent" : "That message is still sending", {
        id: "message-leaving",
        description: how === "handed" ? "To change it, cancel the send in Drafts." : undefined,
      });
    },
    onSent: closeThisSession,
    onQueued: closeThisSession,
    onCancelled: () => {
      const ui = useComposeUi.getState();
      if (ui.intent) return;
      useModals.getState().closeBoxes();
      const nextIntent =
        ownerThreadRef.current && !intent.contextThreadId
          ? { ...intent, contextThreadId: ownerThreadRef.current }
          : intent;
      ui.reopenCompose(nextIntent, surface);
    },
    onDiscarded: closeThisSession,
    onClose: closeThisSession,
  });
  const inlineAvailable = intent.kind !== "new" && slot !== null && !leftConversation;
  const inThread = surface === "inline" && inlineAvailable;
  const visibleSurface = inThread ? "inline" : surface === "fullscreen" ? "fullscreen" : "overlay";

  const letterRef = useLockedLetter(controller.sendLocked);
  const controllerRef = useRef(controller);
  controllerRef.current = controller;
  const typed = useTypedWhileOpening((s) => s.typed);
  const sessionReady = !controller.sessionLoading && controller.draft !== null;
  useEffect(() => {
    if (!sessionReady) return;
    const commands = {
      intentKey: intent.key,
      send: () => controllerRef.current.requestSend(),
      sendAndRemind: () => controllerRef.current.setRemindDialogOpen(true),
      draftForMe: () => controllerRef.current.openHelp(),
    };
    useComposeUi.getState().setCommands(commands);
    return () => {
      if (useComposeUi.getState().commands === commands) useComposeUi.getState().setCommands(null);
    };
  }, [intent.key, sessionReady]);

  useEffect(() => {
    if (surface !== "inline") {
      setSlot(null);
      return;
    }
    let current: HTMLElement | null | undefined;
    const resolve = () => {
      const ownerThread = ownerThreadRef.current ?? intent.contextThreadId;
      const byThread = ownerThread
        ? document.getElementById(`inline-composer-slot-${ownerThread}`)
        : null;
      const fallback = document.getElementById("inline-composer-slot");
      const candidate = byThread ?? fallback;
      const threadMismatch =
        Boolean(ownerThread) &&
        Boolean(candidate?.dataset.threadId) &&
        candidate?.dataset.threadId !== ownerThread;
      const next = threadMismatch ? null : candidate;
      if (next?.dataset.threadId && !ownerThreadRef.current) {
        ownerThreadRef.current = next.dataset.threadId;
      }
      if (next !== current) {
        if (current && (!next || next.dataset.threadId !== current.dataset.threadId))
          setLeftConversation(true);
        current = next;
        setSlot(next);
      }
    };
    resolve();
    const observer = new MutationObserver(resolve);
    observer.observe(document.body, { childList: true, subtree: true });
    return () => observer.disconnect();
  }, [intent.contextThreadId, surface]);

  useEffect(() => {
    if (!leftConversation) return;
    let current = true;
    void controllerRef.current.requestClose().then(() => {
      if (!current) return;
      setLeftConversation(false);
      if (useComposeUi.getState().intent?.key !== intent.key) return;
      setSurface("overlay");
      controllerRef.current.focusEditor();
    });
    return () => {
      current = false;
    };
  }, [intent.key, leftConversation, setSurface]);

  useEffect(() => void toast.dismiss(KEY_HINT_ID), []);

  const sessionLoading = controller.sessionLoading;
  const failed = controller.sessionError !== null;
  const conflictLocked = controller.localCopyChoice?.mode === "conflict";
  useEffect(() => {
    if (conflictLocked) {
      useTypedWhileOpening.getState().cancel();
      return;
    }
    if (sessionLoading || (!failed && controller.draft === null)) return;
    if (failed) useTypedWhileOpening.getState().over();
    else useTypedWhileOpening.getState().opened();
  }, [conflictLocked, controller.draft, failed, sessionLoading]);
  useEffect(() => {
    if (!slot) return;
    const show = () => slot.scrollIntoView({ block: "nearest" });
    const frame = requestAnimationFrame(show);
    const growth = new ResizeObserver(show);
    growth.observe(slot);
    const stop = () => growth.disconnect();
    const settled = setTimeout(stop, SETTLE_MS);
    const own = new AbortController();
    for (const move of ["wheel", "touchmove", "pointerdown"])
      window.addEventListener(move, stop, { passive: true, signal: own.signal });
    return () => {
      cancelAnimationFrame(frame);
      stop();
      own.abort();
      clearTimeout(settled);
    };
  }, [slot, sessionLoading]);

  const htmlDraft = htmlDraftRefusal(controller.sessionError);
  const body = controller.sessionLoading ? (
    <div role="status" className="type-body flex h-40 items-center justify-center px-5 text-text-2">
      {typed ? (
        <span className="min-w-0 whitespace-pre-wrap break-words text-text-1">{typed}</span>
      ) : (
        `Opening ${surfaceTitle.toLowerCase()}…`
      )}
    </div>
  ) : htmlDraft ? (
    <HtmlDraftNotice refusal={htmlDraft} />
  ) : controller.sessionError ? (
    <div className="flex flex-col items-start gap-3 p-5">
      <PageError
        title={`Couldn't open ${surfaceTitle.toLowerCase()}`}
        error={controller.sessionError}
        onRetry={controller.retrySession}
      />
      {controller.reopenSavedDraft && (
        <Button size="sm" variant="outline" onClick={controller.reopenSavedDraft}>
          Open saved draft for review
        </Button>
      )}
    </div>
  ) : controller.draft ? (
    <ComposeEditorPanel controller={controller} inline={inThread} />
  ) : null;

  function changeSurface(next: ComposeSurface) {
    setSurface(next);
    const editorStays = (next === "inline" && inlineAvailable) === inThread;
    if (!editorStays || document.activeElement?.matches("button")) controller.focusEditor();
  }

  function closeInline(event: ReactKeyboardEvent<HTMLDivElement>) {
    if (event.nativeEvent.isComposing || !(event.target instanceof Node)) return;
    if (!event.currentTarget.contains(event.target)) return;
    event.stopPropagation();
    if (event.defaultPrevented || escapeStaysInside(event.target, controller)) return;
    event.preventDefault();
    if (intent.staysOnEscape) {
      leaveLetter();
      if (event.target instanceof HTMLElement) event.target.blur();
      focusPaneIfNothingHasIt();
      return;
    }
    void controller.requestClose().then(focusPaneIfNothingHasIt);
  }

  const beginClose = async () => {
    leaveLetter();
    if (document.activeElement instanceof HTMLElement) document.activeElement.blur();
    focusActivePane();
    setClosing(true);
    try {
      await controller.requestClose();
    } finally {
      setClosing(false);
    }
  };

  const chrome = (
    <div
      data-compose-surface
      data-closing={closing ? "" : undefined}
      data-stays-on-escape={intent.staysOnEscape ? "" : undefined}
      className={cn(
        "flex min-h-0 flex-col overflow-hidden border border-rule",
        inThread
          ? "rounded-xl bg-background sm:min-h-[320px]"
          : "h-full bg-ink-overlay shadow-2xl sm:rounded-2xl",
      )}
      onKeyDown={(event) => {
        if (isComposeActionChord(event, "compose.fullscreen")) {
          event.preventDefault();
          changeSurface(
            surface === "fullscreen" ? (inlineAvailable ? "inline" : "overlay") : "fullscreen",
          );
          return;
        }
        if (inThread && event.key === "Escape") closeInline(event);
      }}
    >
      <div className="flex h-12 shrink-0 items-center justify-between gap-3 border-b border-rule px-5">
        <h2 className="type-title min-w-0 truncate text-text-1">{surfaceTitle}</h2>
        <span data-compose-header-actions className="-mr-2 flex items-center gap-1">
          {inlineAvailable ? (
            <SurfaceButton
              label="Inline"
              active={visibleSurface === "inline"}
              onClick={() => changeSurface("inline")}
              icon={<Minimize2 className="size-3.5" />}
            />
          ) : null}
          <SurfaceButton
            label="Sheet"
            active={visibleSurface === "overlay"}
            onClick={() => changeSurface("overlay")}
            icon={<PictureInPicture2 className="size-3.5" />}
          />
          <SurfaceButton
            label={`Fullscreen (${formatComposeShortcut("Mod+Shift+f")})`}
            active={surface === "fullscreen"}
            onClick={() => changeSurface("fullscreen")}
            icon={<Maximize2 className="size-3.5" />}
          />
          <Tip label="Close composer (saves draft)">
            <Button
              variant="ghost"
              size="icon-sm"
              aria-label="Close composer (saves draft)"
              className="text-text-2"
              onClick={() => void beginClose()}
            >
              <X className="size-4" />
            </Button>
          </Tip>
        </span>
      </div>
      <div ref={letterRef} className="flex min-h-0 flex-1 flex-col">
        {body}
      </div>
    </div>
  );

  if (inThread && slot) {
    return createPortal(chrome, slot);
  }
  if (leftConversation && surface === "inline") return null;

  const fullscreen = surface === "fullscreen";
  return (
    <DialogPrimitive.Root
      open
      onOpenChange={(open) => {
        if (!open) void controller.requestClose();
      }}
    >
      <DialogPrimitive.Portal>
        <DialogPrimitive.Overlay
          data-testid="compose-scrim"
          className={cn(
            "fixed inset-0 z-40 bg-scrim data-[state=open]:animate-in data-[state=open]:fade-in-0",
            scrimMotion,
          )}
        />
        <DialogPrimitive.Content
          aria-label={surfaceTitle}
          aria-describedby={undefined}
          onOpenAutoFocus={(event) => event.preventDefault()}
          onCloseAutoFocus={() => {
            // Radix puts focus back where it was; when that is gone (a key opened the sheet
            // from the page), the pane gets it.
            focusPaneIfNothingHasIt();
          }}
          onInteractOutside={(event) => event.preventDefault()}
          onEscapeKeyDown={(event) => {
            if (escapeStaysInside(event.target, controller)) event.preventDefault();
          }}
          data-window-size={fullscreen ? "" : undefined}
          className={cn(
            "fixed z-40 flex flex-col outline-none data-[state=open]:animate-in data-[state=open]:fade-in-0",
            overlayMotion,
            sheetMotion,
            fullscreen
              ? "inset-0 sm:inset-4"
              : "inset-0 sm:inset-x-auto sm:bottom-4 sm:right-4 sm:top-14 sm:w-[min(720px,calc(100vw-2rem))]",
          )}
        >
          <DialogPrimitive.Title asChild>
            {/* The visible heading is in the chrome; this names the dialog without a second heading. */}
            <span className="sr-only">{surfaceTitle}</span>
          </DialogPrimitive.Title>
          {chrome}
        </DialogPrimitive.Content>
      </DialogPrimitive.Portal>
    </DialogPrimitive.Root>
  );
}

const CHANGES = ["keydown", "beforeinput", "paste", "cut", "drop", "click"] as const;

function useLockedLetter(locked: boolean) {
  const letterRef = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const letter = letterRef.current;
    if (!locked || !letter) return;
    const keepOut = (event: Event) => {
      if (event instanceof KeyboardEvent && !changesText(event)) return;
      event.preventDefault();
      event.stopPropagation();
    };
    const lock = new AbortController();
    for (const change of CHANGES)
      letter.addEventListener(change, keepOut, { capture: true, signal: lock.signal });
    return () => lock.abort();
  }, [locked]);
  return letterRef;
}

function changesText(event: KeyboardEvent): boolean {
  return event.key.length === 1 || EDITING_KEYS.has(event.key);
}

function escapeStaysInside(origin: EventTarget | null, controller: ComposeController): boolean {
  const modals = useModals.getState();
  if (modals.commandPaletteOpen || modals.searchPaletteOpen || modals.helpOpen) return true;
  const target = origin instanceof Element ? origin : null;
  if (
    target?.closest("[data-vim-keys] .cm-editor, [aria-expanded='true'], [data-signatures-open]") ||
    target?.closest(".cm-editor")?.querySelector(".cm-tooltip, .cm-panel")
  )
    return true;
  if (controller.proofOpen) {
    controller.keepMine();
    return true;
  }
  if (controller.helpOpen) {
    controller.closeHelp();
    return true;
  }
  return false;
}

function focusPaneIfNothingHasIt() {
  requestAnimationFrame(() => {
    if (document.activeElement === document.body) focusActivePane();
  });
}

function SurfaceButton({
  label,
  active,
  onClick,
  icon,
}: {
  label: string;
  active: boolean;
  onClick: () => void;
  icon: React.ReactNode;
}) {
  return (
    <Tip label={label}>
      <Button
        variant="ghost"
        size="icon-sm"
        aria-label={label}
        aria-pressed={active}
        className={active ? "bg-signal-soft text-text-1" : "text-text-2"}
        onClick={onClick}
      >
        {icon}
      </Button>
    </Tip>
  );
}

export type { ComposeSurface };
