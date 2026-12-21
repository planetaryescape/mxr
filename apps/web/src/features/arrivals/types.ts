import type { components } from "@/api/generated";
import { optionLetter } from "@/lib/keys/overlayKeys";

export type ModeId = "messages" | "todo" | "updates" | "reading" | "archive";

export const ARRIVAL_BUCKETS = [
  "messages",
  "todo",
  "updates",
  "reading",
  "archive",
  "screened_out",
  "spam",
  "trash",
  "sorting",
] as const;

export type ArrivalBucket = (typeof ARRIVAL_BUCKETS)[number];

export interface ArrivalCount {
  bucket: ArrivalBucket;
  count: number;
  label: string;
}

export interface MoveChoice {
  mode: ModeId;
  label: string;
  key: string;
}

export interface NotSure {
  account_id: string;
  message_id: string;
  thread_id: string;
  sender_email: string;
  sender_name?: string | null;
  subject: string;
  mode: ModeId;
  line: string;
  choices: MoveChoice[];
}

export interface Arrivals {
  classification_report?: components["schemas"]["ClassifyReportData"] | null;
  generated_at: string;
  since: string;
  until: string;
  since_label: string;
  total: number;
  counts: ArrivalCount[];
  also?: ArrivalCount[];
  line: string;
  clear_line?: string | null;
  latest_at?: string | null;
  not_sure?: NotSure[];
  not_sure_pending_total?: number;
  not_sure_line?: string | null;
  not_sure_hint?: string | null;
  track_record?: string | null;
  never_bury: string;
}

export interface ArrivalItem {
  account_id: string;
  message_id: string;
  thread_id: string;
  sender_email: string;
  sender_name?: string | null;
  subject: string;
  date: string;
  first_seen_at: string;
  arrived_in: ArrivalBucket;
  bucket: ArrivalBucket;
  reason?: string | null;
  chip: string;
  moved?: boolean;
  not_sure?: boolean;
  unread?: boolean;
  also_todo?: boolean;
  also_archive?: boolean;
}

export interface ArrivalList {
  since: string;
  until: string;
  bucket?: ArrivalBucket | null;
  total: number;
  items: ArrivalItem[];
}

export interface MoveOutcome {
  account_id: string;
  message_id: string;
  thread_id: string;
  sender_email: string;
  from: ArrivalBucket;
  to: ModeId;
  sender: boolean;
  dry_run: boolean;
  copy: string;
  ask_sender?: string | null;
  hint?: string | null;
  correction_id?: number | null;
  aspect_id?: string | null;
}

export type CorrectionData = components["schemas"]["CorrectionData"];

export type ArrivalsResponse = { kind: "Arrivals"; arrivals: Arrivals };
export type ArrivalListResponse = { kind: "ArrivalList"; list: ArrivalList };
export type ArrivalModesResponse = { kind: "ArrivalModes"; items: ArrivalItem[] };
export type MessageMovedResponse = { kind: "MessageMoved"; outcome: MoveOutcome };
export type MoveUndoneResponse = { kind: "MoveUndone"; correction_id: number; copy: string };
export type CorrectionsResponse = { kind: "Corrections"; corrections: CorrectionData[] };

export function modeThreadPath(bucket: ArrivalBucket, threadId: string): string {
  const id = encodeURIComponent(threadId);
  switch (bucket) {
    case "messages":
      return `/messages/${id}`;
    case "todo":
      return `/todos/${id}`;
    case "updates":
      return `/notices/${id}`;
    case "reading":
      return `/newsletters/${id}`;
    case "archive":
      return `/records/${id}`;
    default:
      return `/m/archive/${id}`;
  }
}

export const moveKeys = (): [string, ModeId][] =>
  (
    [
      ["messages", "move-picker.messages"],
      ["todo", "move-picker.todo"],
      ["updates", "move-picker.updates"],
      ["reading", "move-picker.reading"],
      ["archive", "move-picker.archive"],
    ] as const
  ).map(([mode, id]) => {
    const letter = optionLetter(id);
    return [letter.length === 1 ? letter : "", mode];
  });

export function modeForKey(key: string): ModeId | undefined {
  if (key === "") return undefined;
  return moveKeys().find(([letter]) => letter === key)?.[1];
}

export const MODE_NAMES = {
  messages: "Messages",
  todo: "Todos",
  updates: "Notices",
  reading: "Newsletters",
  archive: "Records",
} as const satisfies Record<ModeId, string>;

export function isMode(bucket: ArrivalBucket): bucket is ModeId {
  return Object.hasOwn(MODE_NAMES, bucket);
}

export const SENDER_MODES: readonly ModeId[] = ["messages", "updates", "reading"];
