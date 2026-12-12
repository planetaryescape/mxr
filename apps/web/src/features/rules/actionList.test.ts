import { expect, test } from "vitest";
import { chooseCategoryAction, hasCategoryActions } from "./api";
import { mailActions } from "./ruleActions";

test("editing a category preserves shell commands and literal label separators", () => {
  const command = "shell:echo hello,add-category:example; echo done";
  const actions = JSON.stringify([command, "mark-read"]);
  expect(hasCategoryActions(actions)).toBe(false);
  const updated = chooseCategoryAction(actions, "personal");
  expect(hasCategoryActions(updated)).toBe(true);
  expect(JSON.parse(updated)).toEqual([command, "mark-read", "add-category:personal"]);
  expect(mailActions(actions)).toBeNull();
  expect(mailActions('["add-label:Invoices, UK","archive"]')).toEqual([
    { kind: "label-add", label: "Invoices, UK" },
    { kind: "archive" },
  ]);
});

test("an incomplete list is preserved until the user finishes editing it", () => {
  const incomplete = '["star",';
  expect(chooseCategoryAction(incomplete, "personal")).toBe(incomplete);
  expect(mailActions(incomplete)).toBeNull();
});
