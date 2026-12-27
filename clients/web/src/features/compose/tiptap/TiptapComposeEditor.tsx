import Placeholder from "@tiptap/extension-placeholder";
import { EditorContent, useEditor, useEditorState, type Editor } from "@tiptap/react";
import StarterKit from "@tiptap/starter-kit";
import { Bold, Italic, List, ListOrdered, RemoveFormatting } from "lucide-react";
import { useEffect, useLayoutEffect, useState } from "react";

import { Button } from "@/components/ui/button";
import { Tip } from "@/components/Tip";
import { createEditorEchoes } from "@/features/compose/editorEchoes";
import { composeCommandOf } from "@/features/compose/session/composeShortcuts";
import { TAKE_CURSOR, typesOutsideLetter } from "@/lib/keys/letterFocus";

import { ForwardedOriginal, KeepsOriginal, Letter, NO_LINE_AFTER } from "./forwardedOriginal";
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
  onDiscard: () => void;
  autoFocus?: boolean;
  inline?: boolean;
  focusNonce?: number;
  readOnly?: boolean;
}

const EDGE = 5;
const SEND_IN_VIEW = { top: 5, right: 5, bottom: 170, left: 5 };

export function TiptapComposeEditor({
  value,
  forwards = false,
  onChange,
  onSave,
  onSend,
  onDiscard,
  autoFocus = false,
  inline = false,
  focusNonce = 0,
  readOnly = false,
}: TiptapComposeEditorProps) {
  const [echoes] = useState(createEditorEchoes);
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
        const run =
          command === "requestDiscard"
            ? onDiscard
            : command === "handleSaveClick"
              ? onSave
              : command === "requestSend"
                ? onSend
                : null;
        if (!run) return false;
        event.preventDefault();
        run();
        return true;
      },
    },
    onCreate: ({ editor: opened }) => {
      if (left.caret > 1 && letterSource(opened.getJSON()) === left.text)
        opened.commands.setTextSelection(left.caret);
    },
    onUpdate: ({ editor: activeEditor }) => {
      const next = letterSource(activeEditor.getJSON());
      echoes.sent(next);
      onChange(next);
    },
  });

  useEffect(() => {
    if (!editor) return;
    return () => {
      left = { text: letterSource(editor.getJSON()), caret: editor.state.selection.from };
    };
  }, [editor]);

  useEffect(() => {
    if (!editor || editor.isDestroyed || echoes.isEcho(value)) return;
    if (letterSource(editor.getJSON()) !== value) {
      editor.commands.setContent(letterDoc(value, forwards), { emitUpdate: false });
    }
  }, [echoes, editor, forwards, value]);

  useEffect(() => {
    if (!editor || editor.isDestroyed || !autoFocus) return;
    window.setTimeout(() => editor.commands.focus("end"), 0);
  }, [autoFocus, editor]);

  useEffect(() => {
    if (!editor || editor.isDestroyed || focusNonce === 0 || typesOutsideLetter()) return;
    const caretIsPlaced = editor.state.selection.from > 1;
    editor.commands.focus(caretIsPlaced ? null : "end");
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
        onClick={() => editor.chain().focus().toggleBulletList().run()}
      >
        <List className="size-3.5" />
      </ToolbarButton>
      <ToolbarButton
        disabled={readOnly}
        label="Ordered list"
        active={active?.orderedList}
        onClick={() => editor.chain().focus().toggleOrderedList().run()}
      >
        <ListOrdered className="size-3.5" />
      </ToolbarButton>
      <LetterLink editor={editor} active={active?.link ?? false} disabled={readOnly} />
      <ToolbarButton
        disabled={readOnly}
        label="Clear formatting"
        onClick={() => editor.chain().focus().clearNodes().unsetAllMarks().run()}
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
