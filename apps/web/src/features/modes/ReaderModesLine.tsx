import { useRouterState } from "@tanstack/react-router";

import { AlsoInLine } from "./AlsoInLine";
import { useThreadModes, type ModeKind } from "./membership";

export function modeOfPath(path: string): ModeKind | null {
  const first = path.split("/").find(Boolean);
  switch (first) {
    case "messages":
    case "desk":
      return "messages";
    case "todos":
    case "todo":
      return "todo";
    case "notices":
    case "updates":
      return "updates";
    case "newsletters":
    case "reading":
      return "reading";
    case "records":
    case "archive":
      return "archive";
    default:
      return null;
  }
}

export function ReaderModesLine({
  threadId,
  inline = false,
}: {
  threadId: string;
  inline?: boolean;
}) {
  const path = useRouterState({ select: (state) => state.location.pathname });
  const modes = useThreadModes(threadId).data;
  return (
    <AlsoInLine
      modes={modes}
      here={modeOfPath(path)}
      inline={inline}
      className={inline ? undefined : "reader-band shrink-0 border-b border-border py-1.5"}
    />
  );
}
