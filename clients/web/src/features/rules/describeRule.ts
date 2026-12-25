import { chooseCategoryAction, ruleActionParts } from "./api";
import { mailAction } from "./ruleActions";
import { MODE_NAMES } from "@/features/arrivals/types";

export type RuleChoice =
  | "none"
  | "treatment:messages"
  | "treatment:updates"
  | "treatment:reading"
  | "archive"
  | "mark-read,archive"
  | "mark-read"
  | "star"
  | "label"
  | "move"
  | "trash"
  | "spam"
  | "other";

export const RULE_CHOICES: readonly (readonly [RuleChoice, string])[] = [
  ["treatment:messages", `Show it in ${MODE_NAMES.messages}`],
  ["treatment:updates", `Show it in ${MODE_NAMES.updates}`],
  ["treatment:reading", `Show it in ${MODE_NAMES.reading}`],
  ["archive", "Archive it"],
  ["mark-read,archive", "Mark it as read and archive it"],
  ["mark-read", "Mark it as read"],
  ["star", "Star it"],
  ["label", "Add a label"],
  ["move", "Move it to a folder"],
  ["trash", "Move it to the trash"],
  ["spam", "Mark it as spam"],
];

const WHOLE_CHOICES = new Set<string>(
  RULE_CHOICES.map(([id]) => id).filter((id) => id !== "label" && id !== "move"),
);

const ADD_CATEGORY = /^add-category:\s*(.+)$/i;
const REMOVE_CATEGORY = /^remove-category:\s*(.+)$/i;
const NAMED = /^(add-label|label|move):(.*)$/i;
const LISTED = new Intl.ListFormat("en", { type: "conjunction" });

function trimmedParts(action: string): string[] | null {
  return (
    ruleActionParts(action)
      ?.map((part) => part.trim())
      .filter(Boolean) ?? null
  );
}

export function readRuleAction(action: string): {
  choice: RuleChoice;
  name: string;
  categoryId: string | null;
} {
  const parts = trimmedParts(action);
  if (!parts) return { choice: "other", name: "", categoryId: null };
  const categoryId = parts.map((part) => part.match(ADD_CATEGORY)?.[1]).find(Boolean) ?? null;
  const main = parts.filter((part) => !ADD_CATEGORY.test(part));
  const joined = main.join(",").toLowerCase();
  if (main.length === 0) return { choice: "none", name: "", categoryId };
  if (WHOLE_CHOICES.has(joined)) return { choice: joined as RuleChoice, name: "", categoryId };
  const named = main.length === 1 ? main[0]?.match(NAMED) : null;
  if (named)
    return {
      choice: named[1]?.toLowerCase() === "move" ? "move" : "label",
      name: named[2]?.trim() ?? "",
      categoryId,
    };
  return { choice: "other", name: "", categoryId };
}

function written(parts: string[], asList: boolean): string {
  return asList || parts.some((part) => /[,;]/.test(part))
    ? JSON.stringify(parts)
    : parts.join(",");
}

export function writeRuleAction(action: string, choice: RuleChoice, name = ""): string {
  const parts = trimmedParts(action);
  if (choice === "other" || !parts) return action;
  const main =
    choice === "none"
      ? []
      : choice === "label" || choice === "move"
        ? [`${choice}:${name}`]
        : choice.split(",");
  return written(
    [...main, ...parts.filter((part) => ADD_CATEGORY.test(part))],
    action.trimStart().startsWith("["),
  );
}

export function writeRuleCategory(action: string, categoryId: string | null): string {
  const parts = trimmedParts(action);
  if (!parts) return action;
  const rest = written(
    parts.filter((part) => !ADD_CATEGORY.test(part)),
    action.trimStart().startsWith("["),
  );
  return categoryId ? chooseCategoryAction(rest, categoryId) : rest;
}

type CategoryName = (id: string) => string | undefined;

function describePart(part: string, categoryName: CategoryName): string {
  const added = part.match(ADD_CATEGORY)?.[1];
  if (added) return `put it in ${categoryName(added) ?? "a category"}`;
  const removed = part.match(REMOVE_CATEGORY)?.[1];
  if (removed) return `take it out of ${categoryName(removed) ?? "a category"}`;
  const whole = RULE_CHOICES.find(([id]) => id === part.toLowerCase())?.[1];
  if (whole) return whole.charAt(0).toLowerCase() + whole.slice(1);
  if (/^shell:/i.test(part)) return "run a command";
  const action = mailAction(part);
  switch (action?.kind) {
    case "read":
      return "mark it as read";
    case "unread":
      return "mark it as unread";
    case "read-and-archive":
      return "mark it as read and archive it";
    case "label-add":
      return `add the label ${action.label}`;
    case "label-remove":
      return `remove the label ${action.label}`;
    case "move":
      return `move it to ${action.label}`;
    default:
      return `“${part}”`;
  }
}

export function describeRuleAction(
  action: string,
  categoryName: CategoryName = () => undefined,
): string {
  const parts = trimmedParts(action);
  if (!parts || parts.length === 0) return "";
  const text = LISTED.format(parts.map((part) => describePart(part, categoryName)));
  return text.charAt(0).toUpperCase() + text.slice(1);
}

const RECORDED_PREFIX: Record<string, string> = {
  AddLabel: "add-label:",
  RemoveLabel: "remove-label:",
  Move: "move:",
  AddCategory: "add-category:",
  RemoveCategory: "remove-category:",
  SetTreatment: "treatment:",
  ShellHook: "shell:",
};
const RECORDED_PLAIN: Record<string, string> = {
  Archive: "archive",
  Trash: "trash",
  Star: "star",
  MarkRead: "mark-read",
  MarkUnread: "mark-unread",
  Spam: "spam",
};

export function describeRecordedActions(
  actions: readonly string[],
  categoryName?: CategoryName,
): string {
  const parts = actions.map((action) => {
    const plain = RECORDED_PLAIN[action];
    if (plain) return plain;
    const [, kind, value] = action.match(/^(\w+) \{ \w+: (.+) \}$/) ?? [];
    const prefix = kind ? RECORDED_PREFIX[kind] : undefined;
    if (!prefix || !value) return action;
    const inner = value.replace(/^\w+\((.*)\)$/, "$1").replace(/^"(.*)"$/, "$1");
    return prefix + (kind === "SetTreatment" ? inner.toLowerCase() : inner);
  });
  return describeRuleAction(JSON.stringify(parts), categoryName);
}
