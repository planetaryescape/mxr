import Placeholder from "@tiptap/extension-placeholder";
import { EditorContent, useEditor, useEditorState, type Editor } from "@tiptap/react";
import StarterKit from "@tiptap/starter-kit";
import { Bold, Italic, Link2, List, ListOrdered, RemoveFormatting } from "lucide-react";
import { useEffect, useLayoutEffect, useState } from "react";

import { Button } from "@/components/ui/button";
import { Tip } from "@/components/Tip";
import { createEditorEchoes } from "@/features/compose/editorEchoes";
import { composeCommandOf } from "@/features/compose/session/composeShortcuts";

interface TiptapComposeEditorProps {
  value: string;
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
    extensions: [StarterKit, Placeholder.configure({ placeholder: "Write the message body..." })],
    content: textToDoc(value),
    editable: !readOnly,
    editorProps: {
      scrollMargin: inline ? SEND_IN_VIEW : EDGE,
      scrollThreshold: inline ? SEND_IN_VIEW : 0,
      attributes: {
        class:
          "type-reading h-full min-h-full w-full max-w-[var(--reading-measure)] px-5 py-6 pb-14 text-text-1 outline-none",
        role: "textbox",
        "aria-label": "Message body",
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
    onUpdate: ({ editor: activeEditor }) => {
      const next = activeEditor.state.doc.textBetween(
        0,
        activeEditor.state.doc.content.size,
        "\n\n",
      );
      echoes.sent(next);
      onChange(next);
    },
  });

  useEffect(() => {
    if (!editor || echoes.isEcho(value)) return;
    const current = editor.state.doc.textBetween(0, editor.state.doc.content.size, "\n\n");
    if (current !== value) {
      editor.commands.setContent(textToDoc(value), { emitUpdate: false });
    }
  }, [echoes, editor, value]);

  useEffect(() => {
    if (!editor || !autoFocus) return;
    window.setTimeout(() => editor.commands.focus("end"), 0);
  }, [autoFocus, editor]);

  useEffect(() => {
    if (!editor) return;
    editor.view.dom.style.height = inline ? "auto" : "";
    editor.view.dom.style.minHeight = inline ? "320px" : "";
  }, [editor, inline]);

  useEffect(() => {
    if (!editor || focusNonce === 0) return;
    const caretIsPlaced = editor.state.selection.from > 1;
    editor.commands.focus(caretIsPlaced ? null : "end");
  }, [editor, focusNonce]);

  useLayoutEffect(() => {
    editor?.setEditable(!readOnly);
  }, [editor, readOnly]);

  return (
    <div className={inline ? "flex flex-col" : "flex h-full min-h-0 flex-col"}>
      <TiptapToolbar editor={editor} />
      <EditorContent
        editor={editor}
        className={inline ? "flex-none overflow-visible" : "min-h-0 flex-1 overflow-auto"}
      />
    </div>
  );
}

function TiptapToolbar({ editor }: { editor: Editor | null }) {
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

  function setLink() {
    if (!editor) return;
    const previous = (editor.getAttributes("link").href as string | undefined) ?? "";
    const url = window.prompt("Link URL", previous);
    if (url === null) return;
    if (!url.trim()) {
      editor.chain().focus().extendMarkRange("link").unsetLink().run();
      return;
    }
    editor.chain().focus().extendMarkRange("link").setLink({ href: url.trim() }).run();
  }

  return (
    <div
      role="toolbar"
      aria-label="Text formatting"
      className="flex w-full shrink-0 items-center gap-0.5 border-b border-rule-soft px-3 py-1"
    >
      <ToolbarButton
        disabled={!editor?.isEditable}
        label="Bold"
        active={active?.bold}
        onClick={() => editor.chain().focus().toggleBold().run()}
      >
        <Bold className="size-3.5" />
      </ToolbarButton>
      <ToolbarButton
        disabled={!editor?.isEditable}
        label="Italic"
        active={active?.italic}
        onClick={() => editor.chain().focus().toggleItalic().run()}
      >
        <Italic className="size-3.5" />
      </ToolbarButton>
      <ToolbarButton
        disabled={!editor?.isEditable}
        label="Bullet list"
        active={active?.bulletList}
        onClick={() => editor.chain().focus().toggleBulletList().run()}
      >
        <List className="size-3.5" />
      </ToolbarButton>
      <ToolbarButton
        disabled={!editor?.isEditable}
        label="Ordered list"
        active={active?.orderedList}
        onClick={() => editor.chain().focus().toggleOrderedList().run()}
      >
        <ListOrdered className="size-3.5" />
      </ToolbarButton>
      <ToolbarButton
        disabled={!editor?.isEditable}
        label="Link"
        active={active?.link}
        onClick={setLink}
      >
        <Link2 className="size-3.5" />
      </ToolbarButton>
      <ToolbarButton
        disabled={!editor?.isEditable}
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

function textToDoc(value: string) {
  const lines = value.split(/\n{2,}/);
  return {
    type: "doc",
    content: (lines.length > 0 ? lines : [""]).map((line) => ({
      type: "paragraph",
      content: line ? [{ type: "text", text: line }] : undefined,
    })),
  };
}
