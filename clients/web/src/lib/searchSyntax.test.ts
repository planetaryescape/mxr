import { expect, test } from "vitest";

import { parseSearchTokens, removeSearchToken } from "./searchSyntax";

test("a name in quotes stays in one filter", () => {
  const query = 'from:"Sam Okafor" lease "signed copy"';
  const tokens = parseSearchTokens(query);
  expect(tokens.map((token) => token.label)).toEqual([
    'from: "Sam Okafor"',
    "lease",
    '"signed copy"',
  ]);
  expect(removeSearchToken(query, tokens[0]!)).toBe('lease "signed copy"');
});

test("a quote that is still open keeps the rest of the words", () => {
  expect(parseSearchTokens('is:unread "signed co').map((token) => token.raw)).toEqual([
    "is:unread",
    '"signed co',
  ]);
});
