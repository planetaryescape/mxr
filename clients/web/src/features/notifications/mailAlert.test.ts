import { expect, test } from "vitest";

import type { DaemonEvent } from "@/api/events";
import type { components } from "@/api/generated";

import { mailAlert } from "./mailAlert";

type Schemas = components["schemas"];

const arrived = (...senders: string[]): DaemonEvent => ({
  type: "NewMessages",
  total: senders.length,
  envelopes: senders.map((email, index): Schemas["Envelope"] => ({
    id: `m-${email}`,
    thread_id: `t-${email}`,
    account_id: "a",
    provider_id: `p-${email}`,
    from: { name: index === 0 ? "Sam Okafor" : null, email },
    to: [],
    cc: [],
    bcc: [],
    subject: `From ${email}`,
    snippet: "",
    date: "2026-12-25T09:00:00Z",
    flags: "",
    has_attachments: false,
    references: [],
    size_bytes: 0,
    unsubscribe: "None",
  })),
});

const needsYou = (...senders: string[]): DaemonEvent => ({
  type: "PeopleAndTodosArrived",
  account_id: "a",
  items: senders.map((email): Schemas["ArrivalItemData"] => ({
    account_id: "a",
    message_id: `m-${email}`,
    thread_id: `t-${email}`,
    sender_email: email,
    sender_name: null,
    subject: `From ${email}`,
    bucket: "messages",
    arrived_in: "messages",
    chip: "",
    date: "2026-12-25T09:00:00Z",
    first_seen_at: "2026-12-25T09:00:00Z",
  })),
});

test("people and to-dos: the sorted mail alerts, all other new mail does not", () => {
  const choice = { about: "people-and-todos", vips: [] } as const;
  expect(mailAlert(arrived("shop@example.com"), choice)).toBeNull();
  expect(mailAlert(needsYou("sam@example.com"), choice)).toEqual({
    title: "sam@example.com",
    body: "From sam@example.com",
    tag: "m-sam@example.com",
    threadId: "t-sam@example.com",
  });
});

test("a VIP alerts once, wherever they are in the batch", () => {
  const choice = { about: "people-and-todos", vips: ["@acme.com"] } as const;
  expect(mailAlert(arrived("shop@example.com", "lee@acme.com"), choice)?.title).toBe(
    "lee@acme.com",
  );
  expect(mailAlert(needsYou("lee@acme.com"), choice)).toBeNull();
});

test("VIPs only: nobody else alerts", () => {
  const choice = { about: "vips", vips: ["lee@acme.com"] } as const;
  expect(mailAlert(needsYou("sam@example.com"), choice)).toBeNull();
  expect(mailAlert(arrived("sam@example.com"), choice)).toBeNull();
  expect(mailAlert(arrived("lee@acme.com"), choice)?.title).toBe("Sam Okafor");
});

test("everything: several emails make one alert that opens the inbox", () => {
  const alert = mailAlert(arrived("a@example.com", "b@example.com", "c@example.com"), {
    about: "everything",
    vips: [],
  });
  expect(alert).toMatchObject({ title: "Sam Okafor and 2 more", threadId: null });
});
