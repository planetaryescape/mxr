import { expect, test } from "vitest";
import { chooseCategoryAction, hasCategoryActions, ruleRunLabel } from "./api";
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

test("a rule row says when the rule last ran and how often it matched", () => {
  const now = new Date("2026-12-17T12:00:00Z");
  expect(ruleRunLabel({ fire_count: 0, last_fired_at: null }, now)).toBe("never ran");
  expect(ruleRunLabel({}, now)).toBe("never ran");
  expect(
    ruleRunLabel({ fire_count: 14, last_fired_at: "2026-12-17T10:00:00+00:00" }, now),
  ).toBe("ran 2 hours ago · 14 matches");
  expect(ruleRunLabel({ fire_count: 1, last_fired_at: "2026-12-17T11:59:30+00:00" }, now)).toBe(
    "ran just now · 1 match",
  );
});
