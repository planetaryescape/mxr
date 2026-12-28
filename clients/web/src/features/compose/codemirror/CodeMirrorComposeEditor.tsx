import { markdown } from "@codemirror/lang-markdown";
import { HighlightStyle, indentService, syntaxHighlighting } from "@codemirror/language";
import { Compartment, EditorState, Prec, StateEffect, StateField } from "@codemirror/state";
import { Decoration, type DecorationSet, EditorView } from "@codemirror/view";
import { tags } from "@lezer/highlight";
import { getCM, Vim, vim } from "@replit/codemirror-vim";
import { basicSetup } from "codemirror";
import { useEffect, useLayoutEffect, useRef, useState } from "react";

import {
  composeCommandOf,
  isComposeActionChord,
  isComposeChord,
} from "@/features/compose/session/composeShortcuts";
import { createEditorEchoes } from "@/features/compose/editorEchoes";
import type { EditorCursorTarget } from "@/features/compose/session/composeController";
import { INSERT_TYPED } from "@/features/compose/typedWhileOpening";
import type { ModelSpan } from "@/features/compose/assist/modelSpans";
import { typesOutsideLetter } from "@/lib/keys/letterFocus";
import { caretFor, rememberCaret } from "./lastCaret";

interface CodeMirrorComposeEditorProps {
  value: string;
  onChange: (value: string) => void;
  onSave: () => void;
  onSend: () => void;
  onDiscard: () => void;
  onClose?: () => void;
  autoFocus?: boolean;
  vimKeys?: boolean;
  quiet?: boolean;
  inline?: boolean;
  onSelectionChange?: (selection: { from: number; to: number } | null) => void;
  modelSpans?: readonly ModelSpan[];
  focusNonce?: number;
  cursorTarget?: EditorCursorTarget | null;
  readOnly?: boolean;
}

const setModelSpans = StateEffect.define<readonly ModelSpan[]>();

const modelSpanField = StateField.define<DecorationSet>({
  create: () => Decoration.none,
  update(marks, transaction) {
    for (const effect of transaction.effects) {
      if (!effect.is(setModelSpans)) continue;
      const length = transaction.state.doc.length;
      return Decoration.set(
        effect.value
          .filter((span) => span.start >= 0 && span.start < span.end && span.end <= length)
          .map((span) => modelSpanMark.range(span.start, span.end)),
        true,
      );
    }
    return marks.map(transaction.changes);
  },
  provide: (field) => EditorView.decorations.from(field),
});

const modelSpanMark = Decoration.mark({ class: "cm-model-span" });

const tokenTheme = EditorView.theme({
  ".cm-model-span": {
    textDecoration: "underline dotted var(--text-3)",
    textDecorationThickness: "1px",
    textUnderlineOffset: "4px",
  },
  "&": {
    height: "100%",
    backgroundColor: "var(--background)",
    color: "var(--foreground)",
    fontSize: "16px",
  },
  ".cm-editor": { height: "100%" },
  ".cm-scroller": {
    overflow: "auto",
    lineHeight: "1.65",
    fontFamily: "var(--font-sans)",
  },
  ".cm-content": {
    minHeight: "100%",
    padding: "20px 20px 56px 20px",
    fontFamily: "var(--font-sans)",
    caretColor: "var(--foreground)",
  },
  ".cm-gutters": { display: "none" },
  ".cm-activeLine": { backgroundColor: "transparent" },
  ".cm-cursor": { borderLeftColor: "var(--foreground)" },
  "&.cm-focused": { outline: "none" },
  ".cm-selectionBackground": {
    backgroundColor: "color-mix(in oklab, var(--primary) 24%, transparent) !important",
  },
});

const textStyle = HighlightStyle.define([
  { tag: [tags.link, tags.url], color: "var(--primary)", textDecoration: "underline" },
  { tag: tags.heading, fontWeight: "600" },
  { tag: tags.strong, fontWeight: "600" },
  { tag: tags.emphasis, fontStyle: "italic" },
  { tag: tags.strikethrough, textDecoration: "line-through" },
  { tag: tags.monospace, fontFamily: "var(--font-mono)" },
  { tag: [tags.processingInstruction, tags.meta, tags.contentSeparator], color: "var(--text-2)" },
]);

const inlineTheme = EditorView.theme({
  "&": { height: "auto" },
  ".cm-editor": { height: "auto" },
  ".cm-scroller": { overflow: "visible" },
  ".cm-content": { minHeight: "320px" },
});

const LETTER_SELECTOR = "[data-compose-surface]";
const CARET_ROOM = 64;

const keepSendInView = EditorView.scrollMargins.of((view) => {
  const letter = view.dom.closest(LETTER_SELECTOR);
  if (!letter) return null;
  const below = letter.getBoundingClientRect().bottom - view.dom.getBoundingClientRect().bottom;
  return { bottom: Math.max(0, below) + CARET_ROOM };
});

const inlineExtensions = [inlineTheme, keepSendInView];

const vimTheme = Prec.highest(
  EditorView.theme({
    ".cm-scroller": { fontFamily: "var(--font-mono)" },
    ".cm-content": { fontFamily: "var(--font-mono)" },
    ".cm-fat-cursor": {
      background: "color-mix(in oklab, var(--foreground) 35%, transparent)",
    },
    "&:not(.cm-focused) .cm-fat-cursor": {
      background: "none",
      outline: "solid 1px color-mix(in oklab, var(--foreground) 45%, transparent)",
    },
  }),
);

export function CodeMirrorComposeEditor({
  value,
  onChange,
  onSave,
  onSend,
  onDiscard,
  onClose,
  autoFocus = false,
  vimKeys = false,
  quiet = false,
  inline = false,
  onSelectionChange,
  modelSpans,
  focusNonce = 0,
  cursorTarget = null,
  readOnly = false,
}: CodeMirrorComposeEditorProps) {
  const hostRef = useRef<HTMLDivElement>(null);
  const viewRef = useRef<EditorView | null>(null);
  const [inlineLayout] = useState(() => new Compartment());
  const [editableLayout] = useState(() => new Compartment());
  const readOnlyRef = useRef(readOnly);
  readOnlyRef.current = readOnly;
  const initialInlineRef = useRef(inline);
  const initialValueRef = useRef(value);
  const initialSpansRef = useRef(modelSpans ?? []);
  const callbacksRef = useRef({ onChange, onSave, onSend, onDiscard, onClose, onSelectionChange });
  callbacksRef.current = { onChange, onSave, onSend, onDiscard, onClose, onSelectionChange };
  const [vimMode, setVimMode] = useState("insert");
  const [echoes] = useState(createEditorEchoes);

  useEffect(() => {
    if (!hostRef.current) return;
    let lastSelection: { from: number; to: number } | null = null;
    const reportSelection = (state: EditorState) => {
      const main = state.selection.main;
      const next = main.empty ? null : { from: main.from, to: main.to };
      if (next?.from === lastSelection?.from && next?.to === lastSelection?.to) return;
      lastSelection = next;
      callbacksRef.current.onSelectionChange?.(next);
    };
    Vim.defineEx("write", "w", () => {
      callbacksRef.current.onSave();
    });
    Vim.defineEx("quit", "q", () => {
      callbacksRef.current.onClose?.();
    });
    const saveAndClose = () => {
      callbacksRef.current.onSave();
      callbacksRef.current.onClose?.();
    };
    Vim.defineEx("wq", "wq", saveAndClose);
    Vim.defineEx("xit", "x", saveAndClose);
    const view = new EditorView({
      parent: hostRef.current,
      state: EditorState.create({
        doc: initialValueRef.current,
        selection: { anchor: caretFor(initialValueRef.current) },
        extensions: [
          Prec.highest(
            EditorView.domEventHandlers({
              keydown: (event) => {
                if (event.repeat && isComposeChord(event)) {
                  event.preventDefault();
                  return true;
                }
                if (isComposeActionChord(event, "compose.save")) {
                  event.preventDefault();
                  callbacksRef.current.onSave();
                  return true;
                }
                if (!isSendChord(event)) return false;
                event.preventDefault();
                callbacksRef.current.onSend();
                return true;
              },
            }),
          ),
          basicSetup,
          markdown({ completeHTMLTags: false }),
          Prec.highest(
            indentService.of((context, pos) => {
              const previous = context.lineAt(pos, -1);
              return /^\s*/.exec(previous.text)?.[0].length ?? 0;
            }),
          ),
          vimKeys ? [vimTheme, vim()] : [],
          tokenTheme,
          syntaxHighlighting(textStyle),
          inlineLayout.of(initialInlineRef.current ? inlineExtensions : []),
          editableLayout.of([
            EditorView.editable.of(!readOnlyRef.current),
            EditorState.readOnly.of(readOnlyRef.current),
          ]),
          EditorView.lineWrapping,
          EditorView.contentAttributes.of({
            "aria-label": "Message body",
            "aria-multiline": "true",
          }),
          modelSpanField.init(() =>
            Decoration.set(
              initialSpansRef.current
                .filter(
                  (span) =>
                    span.start >= 0 &&
                    span.start < span.end &&
                    span.end <= initialValueRef.current.length,
                )
                .map((span) => modelSpanMark.range(span.start, span.end)),
              true,
            ),
          ),
          EditorView.updateListener.of((update) => {
            if (update.docChanged) {
              const next = update.state.doc.toString();
              echoes.sent(next);
              callbacksRef.current.onChange(next);
            }
            if (update.docChanged || update.selectionSet) reportSelection(update.state);
          }),
        ],
      }),
    });
    viewRef.current = view;
    view.contentDOM.addEventListener(INSERT_TYPED, (event) => {
      if (!(event instanceof CustomEvent)) return;
      event.preventDefault();
      view.dispatch(view.state.replaceSelection(String(event.detail)), { userEvent: "input.type" });
    });
    const cm = vimKeys ? getCM(view) : null;
    if (cm) Vim.handleKey(cm, "i", "user");
    cm?.on("vim-mode-change", (event: { mode: string; subMode?: string }) => {
      setVimMode(event.subMode ? `${event.mode} ${event.subMode}` : event.mode);
    });
    const showCaret = () =>
      requestAnimationFrame(() => {
        if (viewRef.current === view)
          view.dispatch({ effects: EditorView.scrollIntoView(view.state.selection.main.head) });
      });
    view.contentDOM.addEventListener("focus", showCaret, { once: true });
    if (autoFocus) window.setTimeout(() => view.focus(), 0);
    return () => {
      rememberCaret(view.state.doc.toString(), view.state.selection.main.head);
      view.destroy();
      viewRef.current = null;
    };
  }, [autoFocus, echoes, editableLayout, inlineLayout, vimKeys]);

  useLayoutEffect(() => {
    const view = viewRef.current;
    if (view) view.dispatch({ effects: inlineLayout.reconfigure(inline ? inlineExtensions : []) });
  }, [inline, inlineLayout]);

  useLayoutEffect(() => {
    const view = viewRef.current;
    if (view)
      view.dispatch({
        effects: editableLayout.reconfigure([
          EditorView.editable.of(!readOnly),
          EditorState.readOnly.of(readOnly),
        ]),
      });
  }, [editableLayout, readOnly]);

  useEffect(() => {
    if (focusNonce > 0 && !typesOutsideLetter()) viewRef.current?.focus();
  }, [focusNonce]);

  const appliedSpans = useRef<readonly ModelSpan[] | undefined>(undefined);
  const lastCursorNonceRef = useRef(0);
  useEffect(() => {
    const view = viewRef.current;
    if (!view) return;
    const current = view.state.doc.toString();
    const textChanged = !echoes.isEcho(value) && value !== current;
    const marksChanged = appliedSpans.current !== modelSpans;
    const cursorChanged =
      cursorTarget !== null && cursorTarget.nonce !== lastCursorNonceRef.current;
    if (!textChanged && !marksChanged && !cursorChanged) return;
    appliedSpans.current = modelSpans;
    if (cursorChanged && cursorTarget) lastCursorNonceRef.current = cursorTarget.nonce;
    const anchor =
      cursorChanged && cursorTarget
        ? Math.max(0, Math.min(cursorTarget.offset, value.length))
        : textChanged
          ? caretFor(value)
          : undefined;
    view.dispatch({
      ...(textChanged ? { changes: { from: 0, to: current.length, insert: value } } : {}),
      ...(anchor !== undefined ? { selection: { anchor } } : {}),
      ...(marksChanged ? { effects: setModelSpans.of(modelSpans ?? []) } : {}),
    });
  }, [cursorTarget, echoes, value, modelSpans]);

  return (
    <div data-vim-keys={vimKeys ? "" : undefined} className="relative flex h-full min-h-0 flex-col">
      <div ref={hostRef} className="min-h-0 flex-1" />
      {!vimKeys ? null : quiet ? (
        <span
          aria-live="polite"
          data-testid="vim-mode"
          className="pointer-events-none absolute bottom-1.5 right-3 font-mono text-2xs lowercase text-muted-foreground/80"
        >
          {vimMode}
        </span>
      ) : (
        <div
          aria-live="polite"
          className="flex h-5 shrink-0 items-center justify-between border-t border-border/60 px-3 font-mono text-2xs uppercase tracking-wide text-muted-foreground"
        >
          <span data-testid="vim-mode">-- {vimMode} --</span>
          <span className="normal-case tracking-normal">:w save · :q close · :wq both</span>
        </div>
      )}
    </div>
  );
}

function isSendChord(event: KeyboardEvent): boolean {
  return composeCommandOf(event) === "requestSend" && !event.altKey;
}
