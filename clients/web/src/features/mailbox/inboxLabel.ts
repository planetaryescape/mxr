import type { MessageLabelView, MessageRowView } from "./types";

function isInbox(label: MessageLabelView): boolean {
  return label.kind !== "user" && label.name.toLowerCase() === "inbox";
}

export function isInInbox(row: Pick<MessageRowView, "labels">): boolean {
  return row.labels?.some(isInbox) ?? false;
}

export function withoutInbox(row: MessageRowView): MessageRowView {
  return isInInbox(row) ? { ...row, labels: row.labels?.filter((label) => !isInbox(label)) } : row;
}
