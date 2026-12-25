import { plural } from "@/lib/format";

import type { MailAction, MailActionPayload } from "./pendingMailOps";
import { VERB_FEEDBACK } from "./verbFeedback";

export function verb(action: MailAction, payload?: MailActionPayload): string {
  const label = payload?.label;
  switch (action) {
    case "move":
      return label ? `Moved to ${label}` : VERB_FEEDBACK.move.pastTense;
    case "route":
      return label ? `Routed to ${label}` : VERB_FEEDBACK.route.pastTense;
    case "label-add":
      return [VERB_FEEDBACK["label-add"].pastTense, label].filter(Boolean).join(" ");
    case "label-remove":
      return `${VERB_FEEDBACK["label-remove"].pastTense} ${label ?? "a label"} from`;
    case "labels":
      return labelChangeVerb(payload);
    default:
      return VERB_FEEDBACK[action].pastTense;
  }
}

const PROGRESS: Record<MailAction, string> = {
  archive: "Archiving {}",
  "read-and-archive": "Marking {} as read and archiving them",
  trash: "Moving {} to Trash",
  spam: "Marking {} as spam",
  star: "Starring {}",
  unstar: "Unstarring {}",
  read: "Marking {} as read",
  unread: "Marking {} as unread",
  move: "Moving {}",
  route: "Moving {}",
  "label-add": "Labelling {}",
  "label-remove": "Removing a label from {}",
  labels: "Updating labels on {}",
  snooze: "Snoozing {}",
};

export function progressTitle(
  action: MailAction,
  count: number,
  payload?: MailActionPayload,
): string {
  const label = payload?.label;
  const title = PROGRESS[action].replace("{}", plural(count, "message"));
  return label && (action === "move" || action === "route") ? `${title} to ${label}` : title;
}

function labelChangeVerb(payload?: MailActionPayload): string {
  const add = payload?.add ?? [];
  const remove = payload?.remove ?? [];
  if (add.length === 1 && remove.length === 0) return verb("label-add", { label: add[0] });
  if (remove.length === 1 && add.length === 0) return verb("label-remove", { label: remove[0] });
  return VERB_FEEDBACK.labels.pastTense;
}

function changePhrase(
  action: MailAction,
  payload: MailActionPayload | undefined,
  form: "base" | "partial",
): string {
  const label = payload?.label;
  const template = VERB_FEEDBACK[action].failure?.[form] ?? `${verb(action, payload)} {}`;
  if (action === "move" || action === "route") return label ? `${template} to ${label}` : template;
  if (action === "label-add" && label) {
    return form === "base" ? `add ${label} to {}` : `Added ${label} to {}`;
  }
  if (action === "label-remove" && label) {
    return form === "base" ? `remove ${label} from {}` : `Removed ${label} from {}`;
  }
  if (action === "labels") {
    const add = payload?.add ?? [];
    const remove = payload?.remove ?? [];
    if (add.length === 1 && remove.length === 0)
      return changePhrase("label-add", { label: add[0] }, form);
    if (remove.length === 1 && add.length === 0) {
      return changePhrase("label-remove", { label: remove[0] }, form);
    }
  }
  return template;
}

export function failureTitle(
  action: MailAction,
  payload: MailActionPayload | undefined,
  object: string,
): string {
  return `Couldn't ${changePhrase(action, payload, "base").replace("{}", object)}`;
}

export function doneTitle(
  action: MailAction,
  payload: MailActionPayload | undefined,
  object: string,
): string {
  return changePhrase(action, payload, "partial").replace("{}", object);
}

export function partialFailureTitle(
  action: MailAction,
  payload: MailActionPayload | undefined,
  object: string,
): string {
  return `${doneTitle(action, payload, object)}; the rest failed`;
}
