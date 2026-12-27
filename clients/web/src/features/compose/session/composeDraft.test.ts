import { describe, expect, test } from "vitest";

import { replyIntent, replyWithBodyIntent } from "../composeUiStore";
import {
  addressList,
  applyPrefill,
  draftFromSession,
  localComposeIssues,
  splitAddresses,
  withFinishedAddresses,
  type ComposeDraftState,
} from "./composeDraft";

function draft(bodyMarkdown: string): ComposeDraftState {
  return {
    draftPath: "/tmp/d.md",
    rawContent: "",
    frontmatter: {
      to: "alice@x.com",
      cc: "",
      bcc: "",
      subject: "Re: Friday",
      from: "",
      attach: [],
    },
    bodyMarkdown,
    issues: [],
    accountId: "acc",
    kind: "reply",
  };
}

describe("applyPrefill", () => {
  test("an AI draft goes above the quoted history of a reply", () => {
    const intent = replyWithBodyIntent("m-1", "yep, friday works");
    const { draft: next, changed } = applyPrefill(draft("> Can you do Friday?"), intent);
    expect(changed).toBe(true);
    expect(next.bodyMarkdown).toBe("yep, friday works\n\n> Can you do Friday?");
    expect(applyPrefill(next, intent).changed).toBe(false);
  });

  test("reply and reply all share the same message-level entry key", () => {
    expect(replyIntent("m-1", "single").key).toBe(replyIntent("m-1", "all").key);
  });
});

test("session hydration keeps the saved reply or forward intent beside editable kind", () => {
  const savedSession = {
    draftPath: "/tmp/saved-forward.md",
    rawContent: "",
    bodyMarkdown: "Forward note",
    frontmatter: {
      to: "pat@example.com",
      cc: "",
      bcc: "",
      subject: "Forwarded subject",
      from: "me@example.com",
      attach: [],
    },
    previewHtml: "",
    issues: [],
    kind: "new",
    draftId: "saved-forward",
    revision: 2,
    draftIntent: "forward" as const,
  };
  const restoredDraft = draftFromSession(savedSession);
  expect(restoredDraft.kind).toBe("new");
  expect(restoredDraft.draftIntent).toBe("forward");
});

describe("addressList", () => {
  test("splits names and bare addresses into the daemon's shape", () => {
    expect(addressList("Pat Lee <pat@example.com>, sam@example.com")).toEqual([
      { name: "Pat Lee", email: "pat@example.com" },
      { name: null, email: "sam@example.com" },
    ]);
  });
});

describe("addresses in To, Cc and Bcc", () => {
  const to = (value: string) => {
    const base = draft("Hello");
    return { ...base, frontmatter: { ...base.frontmatter, to: value } };
  };
  const errors = (value: string) => localComposeIssues(to(value)).map((issue) => issue.message);

  test("a comma inside a quoted name does not split the address", () => {
    const value = '"Doe, Jane" <jane@example.com>, sam@example.com';
    expect(splitAddresses(value)).toEqual(['"Doe, Jane" <jane@example.com>', "sam@example.com"]);
    expect(addressList(value)[0]).toEqual({ name: "Doe, Jane", email: "jane@example.com" });
    expect(errors(value)).toEqual([]);
  });

  test("a quote that is never closed does not hide the next address", () => {
    expect(splitAddresses('"Doe, sam@example.com')).toEqual(['"Doe', "sam@example.com"]);
  });

  test("reads a quote mark inside brackets as text", () => {
    const noted =
      'Alice (12" laptop, grey) <alice@example.com>, Bob (12" laptop) <bob@example.com>';
    expect(splitAddresses(noted)).toEqual([
      'Alice (12" laptop, grey) <alice@example.com>',
      'Bob (12" laptop) <bob@example.com>',
    ]);
  });

  test.each([
    ["John Smith", "“John Smith” has no email address"],
    ["john@", "“john@” is not a whole email address"],
    ["sam@example.com, John Smith", "“John Smith” has no email address"],
    ["John Smith john@example.com", "“John Smith john@example.com” is not a whole email address"],
  ])("%s blocks the send and says why", (value, message) => {
    expect(errors(value)).toEqual([message]);
  });

  test("a save leaves out only what is not an address yet", () => {
    const { frontmatter } = to('"Doe, Jane" <jane@example.com>, John Smith, john@');
    expect(withFinishedAddresses(frontmatter).to).toBe('"Doe, Jane" <jane@example.com>');
    const whole = to("a@example.com,b@example.com").frontmatter;
    expect(withFinishedAddresses(whole)).toEqual(whole);
  });
});
