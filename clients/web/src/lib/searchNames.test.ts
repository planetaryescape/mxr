import { expect, test } from "vitest";

import { nameAsWords } from "./searchNames";

test.each([
  ["from:samir", "samir"],
  ['from:"Sam Okafor"', "Sam Okafor"],
  ["to:alex has:attachment", "alex has:attachment"],
  ["invoice FROM:launchpad.example", "invoice launchpad.example"],
])("%s can be searched as words", (query, words) => {
  expect(nameAsWords(query)).toBe(words);
});

test.each(["from:samir@launchpad.example", "is:unread", "samir", 'from:"sam@example.com"'])(
  "%s needs no change",
  (query) => {
    expect(nameAsWords(query)).toBeNull();
  },
);
