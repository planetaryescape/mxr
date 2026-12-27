import { expect, test } from "vitest";

import { joinWrappedLines } from "./wrappedLines";

test("a paragraph that the sender's program wrapped reads as one paragraph", () => {
  const letter = [
    "Hi Alex,",
    "",
    "Two things changed on our side. The support tier moves from business hours to",
    "extended hours, and the notice period goes from 30 to 60 days. Both are in the",
    "redline.",
    "",
    "Samir",
  ].join("\n");
  expect(joinWrappedLines(letter)).toBe(
    "Hi Alex,\n\nTwo things changed on our side. The support tier moves from business hours to extended hours, and the notice period goes from 30 to 60 days. Both are in the redline.\n\nSamir",
  );
});

test("a name that starts the next line still belongs to the sentence", () => {
  const text =
    "I sent the signed copy of the contract to the office yesterday, so ask\nJordan for it when you get there and tell me if anything is missing.";
  expect(joinWrappedLines(text)).not.toContain("\n");
});

test.each([
  ["a sign-off", "Thanks for the quick answer, I look forward to seeing you all on Monday,\nSam"],
  [
    "a list",
    "Please bring these things to the meeting on Monday morning at the office:\n- the signed contract that we talked about last week\n- your badge",
  ],
  ["an address", "Okafor Lettings\n14 Harbour Street\nPorto\nPortugal"],
  [
    "a short line that a person ended",
    "The first line of this letter is long and reaches the edge of the page.\nCall me\nor write to me",
  ],
  [
    "columns",
    "Item                                   Quantity          Price in euros\ntable                                  2                 140.00",
  ],
  [
    "a quote",
    "This is what the other person wrote to me about it in their last letter\n> we can move the date",
  ],
  [
    "lines longer than any wrap",
    "This one line is written by a program that does not wrap at all, and it goes on well past the usual edge\nthen a new line",
  ],
])("%s keeps its line breaks", (_name, text) => {
  expect(joinWrappedLines(text)).toBe(text);
});
