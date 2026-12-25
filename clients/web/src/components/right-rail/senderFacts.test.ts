import { expect, test } from "vitest";

import { promiseLine } from "./PromiseList";
import type { Commitment, SenderProfile } from "./railPayloads";
import { replyTime, senderFacts, toneFacts } from "./senderFacts";

const now = new Date(2026, 9, 28, 12);

const profile: SenderProfile = {
  account_id: "account",
  email: "maya@example.com",
  first_seen_at: new Date(2026, 0, 5, 9).toISOString(),
  last_seen_at: new Date(2026, 9, 27, 9).toISOString(),
  last_inbound_at: new Date(2026, 9, 27, 9).toISOString(),
  last_outbound_at: null,
  total_inbound: 12,
  total_outbound: 5,
  replied_count: 4,
  cadence_days_p50: 0.5,
  is_list_sender: false,
  open_thread_count: 1,
};

test("says how fast you reply, not how often they write", () => {
  const facts = new Map(senderFacts(profile, now));
  expect(facts.get("Emails")).toBe("12 from them, 5 from you");
  expect(facts.get("You usually reply")).toBe("Within 12 hours");
  expect(facts.get("Not answered yet")).toBe("1 conversation");
  expect(facts.get("Last from you")).toBe("Never");
});

test("one or two replies are not a habit", () => {
  const facts = new Map(senderFacts({ ...profile, replied_count: 2 }, now));
  expect(facts.has("You usually reply")).toBe(false);
});

test("leaves out what is unknown, empty or meaningless for a mailing list", () => {
  const facts = new Map(
    senderFacts(
      { ...profile, is_list_sender: true, total_outbound: 0, cadence_days_p50: null },
      now,
    ),
  );
  expect(facts.get("Emails")).toBe("12 from them");
  expect([...facts.keys()]).toEqual(["Emails", "First email", "Last from them", "Last from you"]);
});

test("reply times read as whole minutes, hours or days", () => {
  expect(replyTime(0)).toBe("1 minute");
  expect(replyTime(1 / 24)).toBe("1 hour");
  expect(replyTime(1.5)).toBe("36 hours");
  expect(replyTime(3)).toBe("3 days");
});

test("tone is a word and needs mail to judge", () => {
  const style = {
    formality_score: 0.2,
    formality_score_theirs: 0.8,
    avg_sentence_len: 9,
    avg_sentence_len_theirs: 14,
    msg_count_used: 5,
    msg_count_used_theirs: 6,
  };
  expect(toneFacts(style)).toEqual([
    ["You write", "Casual"],
    ["They write", "Formal"],
  ]);
  expect(toneFacts({ ...style, msg_count_used: 0 })).toEqual([["They write", "Formal"]]);
});

test("a promise names who made it and when it is due", () => {
  const promise: Commitment = {
    id: "promise-1",
    direction: "yours",
    who_owes: "me@example.com",
    what: "Send the contract",
    email: "maya@example.com",
  };
  expect(promiseLine(promise, "Maya Chen", now)).toBe("You promised");
  expect(promiseLine(promise, undefined, now)).toBe("You promised maya@example.com");
  expect(
    promiseLine(
      { ...promise, direction: "theirs", by_when: "2026-11-05", date_unverified: true },
      "Maya Chen",
      now,
    ),
  ).toMatch(/^Maya Chen promised, due .*5.*\(date unverified\)$/);
});
