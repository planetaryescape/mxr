import { expect, test } from "vitest";

import { rankCommands } from "./rankCommands";

const commands = [
  { label: "Undo last action", description: "Reverse the last archive, trash, move or send" },
  { label: "Find an expert", description: "People in your archive who answered similar questions" },
  { label: "Mark read and archive" },
  { label: "Go to Sent" },
  { label: "Cancel no-reply reminder", description: "Stop the reminder set when it was sent" },
  { label: "Settings" },
  { label: "Rules" },
];
const labels = (query: string) => rankCommands(commands, query).map((item) => item.label);

test("a command is found by its name before any description, and never by scattered letters", () => {
  expect(labels("settings")).toEqual(["Settings"]);
  expect(labels("rules")).toEqual(["Rules"]);
  expect(labels("sent")).toEqual(["Go to Sent", "Cancel no-reply reminder"]);
  expect(labels("arch read")).toEqual(["Mark read and archive"]);
  expect(labels("mra")).toEqual(["Mark read and archive"]);
  expect(labels("dark")).toEqual([]);
});

test("an exact command name ranks strictly above prefix and substring matches", () => {
  const replyCommands = [
    { label: "Reply later…" },
    { label: "Reply all" },
    { label: "Reply" },
    { label: "Quick reply template" },
  ];
  expect(rankCommands(replyCommands, "reply").map((item) => item.label)[0]).toBe("Reply");
  expect(rankCommands(replyCommands, "reply all").map((item) => item.label)[0]).toBe("Reply all");
});
