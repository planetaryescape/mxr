import Placeholder from "@tiptap/extension-placeholder";
import { TextSelection } from "@tiptap/pm/state";
import { EditorContent, useEditor, useEditorState, type Editor } from "@tiptap/react";
import StarterKit from "@tiptap/starter-kit";
import { Bold, Italic, List, ListOrdered, RemoveFormatting } from "lucide-react";
import { useEffect, useLayoutEffect, useRef, useState } from "react";

import { Button } from "@/components/ui/button";
import { Tip } from "@/components/Tip";
import { splitTextRegion } from "@/features/compose/assist/textRegion";
import { createEditorEchoes } from "@/features/compose/editorEchoes";
import type { EditorCursorTarget } from "@/features/compose/session/composeController";
import { composeCommandOf } from "@/features/compose/session/composeShortcuts";
import { TAKE_CURSOR, typesOutsideLetter } from "@/lib/keys/letterFocus";

import {
  ForwardedOriginal,
  KeepsOriginal,
  Letter,
  NO_LINE_AFTER,
  noteEndPosition,
} from "./forwardedOriginal";
import { LetterLink } from "./LetterLink";
import { AsWritten, letterDoc, letterSource } from "./letterMarkdown";
import { PASTED_RULES, TYPED_RULES, TypedFormatting } from "./typedFormatting";

let left = { text: "", caret: 0 };

interface TiptapComposeEditorProps {
  value: string;
  forwards?: boolean;
  onChange: (value: string) => void;
  onSave: () => void;
  onSend: () => void;
  onSendAndArchive?: () => void;
  onDiscard: () => void;
  autoFocus?: boolean;
  inline?: boolean;
  focusNonce?: number;
  cursorTarget?: EditorCursorTarget | null;
  readOnly?: boolean;
}

const EDGE = 5;
const SEND_IN_VIEW = { top: 5, right: 5, bottom: 170, left: 5 };

export function normalizePastedTables(html: string): string {
  if (!/<table\b/i.test(html) || typeof DOMParser === "undefined") return html;
  const doc = new DOMParser().parseFromString(html, "text/html");
  const tables = [...doc.body.querySelectorAll("table")].filter(
    (table) => !table.parentElement?.closest("table"),
  );
  for (const table of tables) {
    const fragment = doc.createDocumentFragment();
    const rows = table.querySelectorAll("tr");
    for (const row of rows) {
      const cells = [...row.children]
        .filter((cell) => cell.tagName === "TD" || cell.tagName === "TH")
        .map((cell) => (cell.textContent ?? "").replace(/\s+/g, " ").trim())
        .filter(Boolean);
      if (cells.length === 0) continue;
      const paragraph = doc.createElement("p");
      paragraph.textContent = cells.join(" | ");
      fragment.appendChild(paragraph);
    }
    table.replaceWith(fragment);
  }
  return doc.body.innerHTML;
}

function defaultEndSelection(editor: Editor, source: string): number {
  const { doc } = editor.state;
  const noteEnd = Math.max(1, noteEndPosition(doc) - 1);
  const region = splitTextRegion(source);
  if (!region.text) return 1;
  if (!region.suffix.trim()) return noteEnd;
  return positionForMarkdownOffset(editor, region.prefix.length + region.text.length) ?? noteEnd;
}

function positionForMarkdownOffset(editor: Editor, offset: number): number | null {
  const { doc } = editor.state;
  const noteEnd = Math.max(1, noteEndPosition(doc) - 1);
  const full = letterSource(editor.getJSON());
  const clamped = Math.max(0, Math.min(offset, full.length));
  if (clamped >= full.trimEnd().length) return noteEnd;
  const targetPrefix = full.slice(0, clamped);
  const plainTarget = targetPrefix
    .replace(/\r\n/g, "\n")
    .replace(/^[ \t]*#{1,6}\s+/gm, "")
    .replace(/^[ \t]*(?:[-*+]|\d+[.)])\s+/gm, "")
    .replace(/[*_~`]/g, "")
    .replace(/\n+/g, "\n")
    .trimEnd();
  if (!plainTarget) return 1;
  let collected = "";
  let foundPos: number | null = null;
  doc.nodesBetween(0, noteEndPosition(doc), (node, pos) => {
    if (foundPos !== null) return false;
    if (node.type.name === "forwardedOriginal") return false;
    if (node.isText && node.text) {
      const next = collected + node.text;
      if (next.length >= plainTarget.length) {
        foundPos = Math.min(noteEnd, pos + (plainTarget.length - collected.length));
        return false;
      }
      collected = next;
    } else if (node.type.name === "hardBreak" || (node.isBlock && collected.length > 0)) {
      if (!collected.endsWith("\n")) collected += "\n";
      if (collected.length >= plainTarget.length) {
        foundPos = Math.min(noteEnd, pos);
        return false;
      }
    }
    return true;
  });
  return foundPos ?? noteEnd;
}

function clampSelectionToNote(editor: Editor): void {
  const { doc, selection } = editor.state;
  if (doc.lastChild?.type.name !== "forwardedOriginal") return;
  const maxPos = Math.max(1, noteEndPosition(doc) - 1);
  if (selection.to <= maxPos) return;
  const from = Math.min(selection.from, maxPos);
  editor.view.dispatch(editor.state.tr.setSelection(TextSelection.create(doc, from, maxPos)));
}

export function TiptapComposeEditor({
  value,
  forwards = false,
  onChange,
  onSave,
  onSend,
  onSendAndArchive,
  onDiscard,
  autoFocus = false,
  inline = false,
  focusNonce = 0,
  cursorTarget = null,
  readOnly = false,
}: TiptapComposeEditorProps) {
  const [echoes] = useState(createEditorEchoes);
  const callbacksRef = useRef({ onSave, onSend, onSendAndArchive, onDiscard });
  callbacksRef.current = { onSave, onSend, onSendAndArchive, onDiscard };
  const lastCursorNonceRef = useRef(0);
  const editor = useEditor({
    extensions: [
      StarterKit.configure({
        document: false,
        trailingNode: NO_LINE_AFTER,
        underline: false,
        link: { autolink: false, openOnClick: false, defaultProtocol: "https" },
      }),
      Letter,
      ForwardedOriginal,
      KeepsOriginal,
      AsWritten,
      TypedFormatting,
      Placeholder.configure({ placeholder: "Write the message body..." }),
    ],
    enableInputRules: TYPED_RULES,
    enablePasteRules: PASTED_RULES,
    content: letterDoc(value, forwards),
    editable: !readOnly,
    editorProps: {
      transformPastedHTML: normalizePastedTables,
      scrollMargin: inline ? SEND_IN_VIEW : EDGE,
      scrollThreshold: inline ? SEND_IN_VIEW : 0,
      attributes: {
        class:
          "assistant-prose type-reading h-full min-h-full w-full max-w-[var(--reading-measure)] px-5 py-6 pb-14 text-text-1 outline-none",
        role: "textbox",
        "aria-label": "Message body",
      },
      handleDOMEvents: {
        keydown: (_view, event) => event.key === "Escape" && !event.isComposing,
        [TAKE_CURSOR]: (view, event) => {
          event.preventDefault();
          view.focus();
          return true;
        },
      },
      handleKeyDown: (_view, event) => {
        const command = composeCommandOf(event);
        if (!command) return false;
        if (event.repeat) {
          event.preventDefault();
          return true;
        }
        const {
          onDiscard: discard,
          onSave: save,
          onSend: send,
          onSendAndArchive: sendAndArchive,
        } = callbacksRef.current;
        const run =
          command === "requestDiscard"
            ? discard
            : command === "handleSaveClick"
              ? save
              : command === "requestSend"
                ? send
                : command === "requestSendAndArchive"
                  ? sendAndArchive
                  : null;
        if (!run) return false;
        event.preventDefault();
        run();
        return true;
      },
    },
    onUpdate: ({ editor: activeEditor }) => {
      const next = letterSource(activeEditor.getJSON());
      echoes.sent(next);
      onChange(next);
    },
  });

  useEffect(() => {
    if (!editor || editor.isDestroyed) return;
    const initialText = letterSource(editor.getJSON());
    if (left.caret > 1 && initialText === left.text) {
      editor.commands.setTextSelection(left.caret);
    } else {
      editor.commands.setTextSelection(defaultEndSelection(editor, initialText));
    }
    return () => {
      if (!editor.isDestroyed)
        left = { text: letterSource(editor.getJSON()), caret: editor.state.selection.from };
    };
  }, [editor]);

  useEffect(() => {
    if (!editor || editor.isDestroyed) return;
    const textChanged = !echoes.isEcho(value) && letterSource(editor.getJSON()) !== value;
    const cursorChanged =
      cursorTarget !== null && cursorTarget.nonce !== lastCursorNonceRef.current;
    if (!textChanged && !cursorChanged) return;
    if (textChanged) {
      editor.commands.setContent(letterDoc(value, forwards), { emitUpdate: false });
    }
    if (cursorChanged && cursorTarget) {
      lastCursorNonceRef.current = cursorTarget.nonce;
      const pos = positionForMarkdownOffset(editor, cursorTarget.offset);
      if (pos !== null) editor.commands.setTextSelection(pos);
    }
  }, [cursorTarget, echoes, editor, forwards, value]);

  useEffect(() => {
    if (!editor || editor.isDestroyed || !autoFocus) return;
    window.setTimeout(() => {
      const pos = defaultEndSelection(editor, letterSource(editor.getJSON()));
      editor.commands.focus(pos);
    }, 0);
  }, [autoFocus, editor]);

  useEffect(() => {
    if (!editor || editor.isDestroyed || focusNonce === 0 || typesOutsideLetter()) return;
    const caretIsPlaced = editor.state.selection.from > 1;
    const targetPos = caretIsPlaced
      ? null
      : defaultEndSelection(editor, letterSource(editor.getJSON()));
    editor.commands.focus(targetPos);
  }, [editor, focusNonce]);

  useLayoutEffect(() => {
    editor?.setEditable(!readOnly, false);
  }, [editor, readOnly]);

  return (
    <div className={inline ? "flex flex-1 flex-col" : "flex h-full min-h-0 flex-col"}>
      <TiptapToolbar editor={editor} readOnly={readOnly} />
      <EditorContent
        editor={editor}
        className={
          inline
            ? "flex flex-1 flex-col overflow-visible [&>.tiptap]:flex-1"
            : "min-h-0 flex-1 overflow-auto"
        }
      />
    </div>
  );
}

function TiptapToolbar({ editor, readOnly }: { editor: Editor | null; readOnly: boolean }) {
  const active = useEditorState({
    editor,
    selector: ({ editor: instance }) =>
      instance
        ? {
            bold: instance.isActive("bold"),
            italic: instance.isActive("italic"),
            bulletList: instance.isActive("bulletList"),
            orderedList: instance.isActive("orderedList"),
            link: instance.isActive("link"),
          }
        : null,
  });
  if (!editor) return null;

  return (
    <div
      role="toolbar"
      aria-label="Text formatting"
      className="flex w-full shrink-0 items-center gap-0.5 border-b border-rule-soft px-3 py-1"
    >
      <ToolbarButton
        disabled={readOnly}
        label="Bold"
        active={active?.bold}
        onClick={() => editor.chain().focus().toggleBold().run()}
      >
        <Bold className="size-3.5" />
      </ToolbarButton>
      <ToolbarButton
        disabled={readOnly}
        label="Italic"
        active={active?.italic}
        onClick={() => editor.chain().focus().toggleItalic().run()}
      >
        <Italic className="size-3.5" />
      </ToolbarButton>
      <ToolbarButton
        disabled={readOnly}
        label="Bullet list"
        active={active?.bulletList}
        onClick={() => {
          clampSelectionToNote(editor);
          editor.chain().focus().toggleBulletList().run();
        }}
      >
        <List className="size-3.5" />
      </ToolbarButton>
      <ToolbarButton
        disabled={readOnly}
        label="Ordered list"
        active={active?.orderedList}
        onClick={() => {
          clampSelectionToNote(editor);
          editor.chain().focus().toggleOrderedList().run();
        }}
      >
        <ListOrdered className="size-3.5" />
      </ToolbarButton>
      <LetterLink editor={editor} active={active?.link ?? false} disabled={readOnly} />
      <ToolbarButton
        disabled={readOnly}
        label="Clear formatting"
        onClick={() => {
          clampSelectionToNote(editor);
          editor.chain().focus().clearNodes().unsetAllMarks().run();
        }}
      >
        <RemoveFormatting className="size-3.5" />
      </ToolbarButton>
    </div>
  );
}

function ToolbarButton({
  label,
  active,
  onClick,
  children,
  disabled = false,
}: {
  label: string;
  active?: boolean;
  onClick: () => void;
  children: React.ReactNode;
  disabled?: boolean;
}) {
  return (
    <Tip label={label}>
      <Button
        type="button"
        variant={active ? "secondary" : "ghost"}
        size="icon-xs"
        className="pointer-coarse:size-11"
        aria-label={label}
        disabled={disabled}
        aria-pressed={active ?? false}
        onMouseDown={(event) => event.preventDefault()}
        onClick={onClick}
      >
        {children}
      </Button>
    </Tip>
  );
}
