import { describe, expect, test } from "vitest";

import {
  describeRecordedActions,
  describeRuleAction,
  readRuleAction,
  writeRuleAction,
  writeRuleCategory,
} from "./describeRule";

const names = (id: string) => ({ travel: "Travel" })[id];

test("says each step in words", () => {
  expect(describeRuleAction("mark-read,add-label:Receipts,archive")).toBe(
    "Mark it as read, add the label Receipts, and archive it",
  );
  expect(describeRuleAction("treatment:reading,add-category:travel", names)).toBe(
    "Show it in Newsletters and put it in Travel",
  );
  expect(describeRuleAction("")).toBe("");
});

test("says what a past run did", () => {
  expect(
    describeRecordedActions(["MarkRead", 'AddLabel { label: "Invoices, UK" }', "Archive"]),
  ).toBe("Mark it as read, add the label Invoices, UK, and archive it");
  expect(describeRecordedActions(["SetTreatment { treatment: Reading }"])).toBe(
    "Show it in Newsletters",
  );
});

describe("the choice and the written action stay the same rule", () => {
  test.each(["archive", "mark-read,archive", "treatment:updates", "label:Receipts", "move:Work"])(
    "%s survives a round trip",
    (action) => {
      const { choice, name } = readRuleAction(action);
      expect(choice).not.toBe("other");
      expect(writeRuleAction("", choice, name)).toBe(action);
    },
  );

  test("a label with a comma stays one label", () => {
    const written = writeRuleAction("", "label", "Invoices, UK");
    expect(readRuleAction(written)).toMatchObject({ choice: "label", name: "Invoices, UK" });
  });

  test("a new choice keeps the category, and a new category keeps the choice", () => {
    const withCategory = writeRuleCategory("archive", "travel");
    expect(readRuleAction(withCategory)).toEqual({
      choice: "archive",
      name: "",
      categoryId: "travel",
    });
    expect(readRuleAction(writeRuleAction(withCategory, "star"))).toMatchObject({
      choice: "star",
      categoryId: "travel",
    });
    expect(writeRuleCategory(withCategory, null)).toBe("archive");
    expect(readRuleAction(writeRuleCategory(withCategory, "home")).categoryId).toBe("home");
  });

  test("steps this page can't show as one choice are never rewritten", () => {
    const several = '["shell:echo a, b","star"]';
    expect(readRuleAction(several).choice).toBe("other");
    expect(writeRuleAction(several, "other")).toBe(several);
    expect(JSON.parse(writeRuleCategory(several, "travel"))).toEqual([
      "shell:echo a, b",
      "star",
      "add-category:travel",
    ]);
  });
});
