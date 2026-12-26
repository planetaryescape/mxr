import { Extension, markInputRule } from "@tiptap/react";

const SIGNS = [
  ["bold", /(?:^|\s)\*\*(?=[^\s*])([^*]*[^\s*])\*\*$/],
  ["bold", /(?:^|\s)__(?=[^\s_])([^_]*[^\s_])__$/],
  ["italic", /(?:^|\s)\*(?=[^\s*])([^*]*[^\s*])\*$/],
  ["italic", /(?:^|\s)_(?=[^\s_])([^_]*[^\s_])_$/],
  ["strike", /(?:^|\s)~~(?=[^\s~])([^~]*[^\s~])~~$/],
] as const;

export const TypedFormatting = Extension.create({
  name: "typedFormatting",
  addInputRules() {
    const { marks } = this.editor.schema;
    return SIGNS.flatMap(([name, find]) => {
      const type = marks[name];
      return type ? [markInputRule({ find, type })] : [];
    });
  },
});

export const TYPED_RULES = [
  TypedFormatting.name,
  "code",
  "heading",
  "bulletList",
  "orderedList",
  "blockquote",
  "codeBlock",
  "horizontalRule",
];

export const PASTED_RULES = ["link"];
