import { Extension, Node, type JSONContent } from "@tiptap/react";
import { Fragment, Slice, type Node as PmNode } from "@tiptap/pm/model";
import { Plugin, TextSelection } from "@tiptap/pm/state";

import { originalOffset } from "@/features/compose/assist/textRegion";

const NAME = "forwardedOriginal";
const LOOK = "mt-4 whitespace-pre-wrap! break-words text-text-2";

export const Letter = Node.create({
  name: "doc",
  topNode: true,
  content: `block+ ${NAME}?`,
});

export const ForwardedOriginal = Node.create({
  name: NAME,
  atom: true,
  selectable: false,
  addAttributes: () => ({ source: { default: "", rendered: false } }),
  renderHTML: ({ node }) => ["div", { class: LOOK }, String(node.attrs.source)],
  renderText: ({ node }) => String(node.attrs.source),
  addNodeView:
    () =>
    ({ node }) => {
      const dom = document.createElement("div");
      dom.className = LOOK;
      dom.dataset.forwardedOriginal = "";
      dom.textContent = String(node.attrs.source);
      return { dom, ignoreMutation: () => true };
    },
});

export function noteEndPosition(doc: PmNode): number {
  const last = doc.lastChild;
  if (last?.type.name === NAME) return Math.max(1, doc.content.size - last.nodeSize);
  return doc.content.size;
}

function stripOriginalFromFragment(fragment: Fragment): Fragment {
  const kept: PmNode[] = [];
  fragment.forEach((child) => {
    if (child.type.name === NAME) return;
    kept.push(
      child.content.size > 0 ? child.copy(stripOriginalFromFragment(child.content)) : child,
    );
  });
  return Fragment.fromArray(kept);
}

export const KeepsOriginal = Extension.create({
  name: "keepsOriginal",
  addKeyboardShortcuts() {
    return {
      "Mod-a": () => {
        const { doc } = this.editor.state;
        if (doc.lastChild?.type.name !== NAME) return false;
        const end = noteEndPosition(doc);
        const tr = this.editor.state.tr.setSelection(
          TextSelection.create(doc, 1, Math.max(1, end - 1)),
        );
        this.editor.view.dispatch(tr);
        return true;
      },
    };
  },
  addProseMirrorPlugins: () => [
    new Plugin({
      props: {
        transformCopied: (slice) => {
          const stripped = stripOriginalFromFragment(slice.content);
          if (stripped.eq(slice.content)) return slice;
          return new Slice(stripped, slice.openStart, slice.openEnd);
        },
        handleDOMEvents: {
          keydown: (view, event) => {
            if (event.metaKey || event.ctrlKey || event.altKey || event.key === "Shift")
              return false;
            if (!isInOriginal(document.getSelection()?.anchorNode)) return false;
            view.focus();
            if (event.key !== "Backspace" && event.key !== "Delete") return false;
            event.preventDefault();
            return true;
          },
        },
      },
      appendTransaction: (transactions, before, { doc, tr }) => {
        const original = before.doc.lastChild;
        if (original?.type.name !== NAME || doc.lastChild?.type.name === NAME) return null;
        if (transactions.some((transaction) => transaction.getMeta("preventUpdate"))) return null;
        return tr.insert(doc.content.size, original);
      },
    }),
  ],
});

function isInOriginal(node: globalThis.Node | null | undefined): boolean {
  return node?.parentElement?.closest("[data-forwarded-original]") != null;
}

export const NO_LINE_AFTER = { notAfter: [NAME] };

interface ForwardParts {
  note: string;
  original: JSONContent[];
}

export function splitOriginal(source: string): ForwardParts {
  const at = originalOffset(source);
  const original = source.slice(at);
  return {
    note: source.slice(0, at),
    original: original ? [{ type: NAME, attrs: { source: original } }] : [],
  };
}

export function originalOf(doc: JSONContent): string {
  const last = doc.content?.at(-1);
  return last?.type === NAME ? String(last.attrs?.source ?? "") : "";
}
