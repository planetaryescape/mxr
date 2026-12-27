import { Extension, Node, type JSONContent } from "@tiptap/react";
import { Plugin } from "@tiptap/pm/state";

const NAME = "forwardedOriginal";
const LOOK = "mt-4 whitespace-pre-wrap! break-words text-text-2";
const STARTS = /^(?!>)(.*?)---------- Forwarded message ----------/m;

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

export const KeepsOriginal = Extension.create({
  name: "keepsOriginal",
  addProseMirrorPlugins: () => [
    new Plugin({
      props: {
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
  const found = STARTS.exec(source);
  if (!found) return { note: source, original: [] };
  const at = found.index + (found[1]?.length ?? 0);
  return {
    note: source.slice(0, at),
    original: [{ type: NAME, attrs: { source: source.slice(at) } }],
  };
}

export function originalOf(doc: JSONContent): string {
  const last = doc.content?.at(-1);
  return last?.type === NAME ? String(last.attrs?.source ?? "") : "";
}
