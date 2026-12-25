import { formatDay, formatDayTime, plural } from "@/lib/format";
import { tone } from "@/lib/tone";
import { formatBytes } from "@/lib/utils";

import type { ContactStyle, SenderProfile } from "./railPayloads";

const REPLIES_FOR_A_HABIT = 3;

export function senderFacts(profile: SenderProfile, now = new Date()): Array<[string, string]> {
  const twoWay = profile.total_outbound > 0;
  const attachments = profile.attachment_count ?? 0;
  const bytes = (profile.inbound_storage_bytes ?? 0) + (profile.outbound_storage_bytes ?? 0);
  const facts: Array<[string, string]> = [
    [
      "Emails",
      twoWay
        ? `${profile.total_inbound} from them, ${profile.total_outbound} from you`
        : `${profile.total_inbound} from them`,
    ],
  ];
  if (profile.open_thread_count > 0 && !profile.is_list_sender) {
    facts.push(["Not answered yet", plural(profile.open_thread_count, "conversation")]);
  }
  if (profile.cadence_days_p50 != null && profile.replied_count >= REPLIES_FOR_A_HABIT) {
    facts.push(["You usually reply", `Within ${replyTime(profile.cadence_days_p50)}`]);
  }
  facts.push(
    ["First email", formatDay(profile.first_seen_at, now)],
    ["Last from them", formatDayTime(profile.last_inbound_at, now) || "Never"],
    ["Last from you", formatDayTime(profile.last_outbound_at, now) || "Never"],
  );
  if (attachments > 0) {
    facts.push([
      "Attachments",
      `${plural(attachments, "file")}, ${formatBytes(profile.attachment_bytes ?? 0)}`,
    ]);
  }
  if (bytes > 0) facts.push(["Space used", formatBytes(bytes)]);
  return facts;
}

export function toneFacts(style: ContactStyle): Array<[string, string]> {
  return [
    ...(style.msg_count_used > 0
      ? [["You write", tone(style.formality_score)] satisfies [string, string]]
      : []),
    ...(style.msg_count_used_theirs > 0
      ? [["They write", tone(style.formality_score_theirs)] satisfies [string, string]]
      : []),
  ];
}

export function replyTime(days: number): string {
  const minutes = Math.max(1, Math.ceil(days * 24 * 60));
  if (minutes < 60) return plural(minutes, "minute");
  const hours = Math.ceil(minutes / 60);
  return hours < 48 ? plural(hours, "hour") : plural(Math.ceil(hours / 24), "day");
}
