/* @vitest-environment jsdom */

import { render, screen } from "@testing-library/react";
import { expect, test } from "vitest";

import { AccountIdentitiesContext, identitiesFrom } from "@/features/accounts/useAccountIdentities";
import type { RuntimeAccount } from "@/features/compose/api";
import { MailboxRow } from "./MailboxRow";
import type { MessageRowView } from "./types";

const ownAccount = {
  account_id: "acc-1",
  email: "alex@demo.mxr.local",
  name: "Alex Demo",
  enabled: true,
  is_default: true,
  provider_kind: "fake",
  editable: "full",
  source: "config",
} as unknown as RuntimeAccount;

function sentRow(overrides: Partial<MessageRowView> = {}): MessageRowView {
  return {
    id: "msg-sent-1",
    kind: "thread",
    account_id: "acc-1",
    thread_id: "thread-sent-1",
    provider_id: "prov-1",
    sender: "Alex Demo",
    sender_detail: "alex@demo.mxr.local",
    to: [{ name: "Ada Lovelace", email: "ada@example.com" }],
    subject: "Following up",
    snippet: "Thanks for the update",
    date: "2026-12-28T01:00:00Z",
    date_label: "1:00am",
    date_full: "28 Dec 2026, 1:00am",
    date_relative: "1h ago",
    unread: false,
    starred: false,
    has_attachments: false,
    message_count: 1,
    ...overrides,
  };
}

test("Sent and All Mail show To: <recipient> for a newly sent letter", () => {
  const identities = identitiesFrom([ownAccount], false);
  const { rerender } = render(
    <AccountIdentitiesContext.Provider value={identities}>
      <ul>
        <MailboxRow
          row={sentRow()}
          domId="row-1"
          selected={false}
          position={1}
          setSize={1}
          lit={false}
          via="key"
          selecting={false}
          sentLens
          onOpen={() => undefined}
          onToggleSelection={() => undefined}
          onQuickAction={() => undefined}
        />
      </ul>
    </AccountIdentitiesContext.Provider>,
  );

  expect(screen.getByText("To: Ada Lovelace")).toBeVisible();

  rerender(
    <AccountIdentitiesContext.Provider value={identities}>
      <ul>
        <MailboxRow
          row={sentRow()}
          domId="row-1"
          selected={false}
          position={1}
          setSize={1}
          lit={false}
          via="key"
          selecting={false}
          sentLens={false}
          onOpen={() => undefined}
          onToggleSelection={() => undefined}
          onQuickAction={() => undefined}
        />
      </ul>
    </AccountIdentitiesContext.Provider>,
  );

  expect(screen.getByText("To: Ada Lovelace")).toBeVisible();
});

test("incoming messages still show the sender name", () => {
  const identities = identitiesFrom([ownAccount], false);
  render(
    <AccountIdentitiesContext.Provider value={identities}>
      <ul>
        <MailboxRow
          row={sentRow({
            sender: "Ada Lovelace",
            sender_detail: "ada@example.com",
            to: [{ name: "Alex Demo", email: "alex@demo.mxr.local" }],
          })}
          domId="row-2"
          selected={false}
          position={1}
          setSize={1}
          lit={false}
          via="key"
          selecting={false}
          onOpen={() => undefined}
          onToggleSelection={() => undefined}
          onQuickAction={() => undefined}
        />
      </ul>
    </AccountIdentitiesContext.Provider>,
  );

  expect(screen.getByText("Ada Lovelace")).toBeVisible();
  expect(screen.queryByText(/^To: /)).toBeNull();
});

test("To: Ada Lovelace rows show AL avatar initials on both Sent and All Mail", () => {
  const identities = identitiesFrom([ownAccount], false);
  const allMailRow = sentRow({
    sender: "To: Ada Lovelace",
    sender_detail: "ada@example.com",
    to: [{ name: "Ada Lovelace", email: "ada@example.com" }],
  });
  const { rerender } = render(
    <AccountIdentitiesContext.Provider value={identities}>
      <ul>
        <MailboxRow
          row={allMailRow}
          domId="row-3"
          selected={false}
          position={1}
          setSize={1}
          lit={false}
          via="key"
          selecting={false}
          sentLens
          onOpen={() => undefined}
          onToggleSelection={() => undefined}
          onQuickAction={() => undefined}
        />
      </ul>
    </AccountIdentitiesContext.Provider>,
  );

  expect(screen.getByText("To: Ada Lovelace")).toBeVisible();
  expect(screen.getByText("AL")).toBeInTheDocument();
  expect(screen.queryByText("TL")).toBeNull();

  rerender(
    <AccountIdentitiesContext.Provider value={identities}>
      <ul>
        <MailboxRow
          row={allMailRow}
          domId="row-3"
          selected={false}
          position={1}
          setSize={1}
          lit={false}
          via="key"
          selecting={false}
          sentLens={false}
          onOpen={() => undefined}
          onToggleSelection={() => undefined}
          onQuickAction={() => undefined}
        />
      </ul>
    </AccountIdentitiesContext.Provider>,
  );

  expect(screen.getByText("To: Ada Lovelace")).toBeVisible();
  expect(screen.getByText("AL")).toBeInTheDocument();
  expect(screen.queryByText("TL")).toBeNull();
});

test("incoming sender literally named To: Sales Support keeps TS avatar initials", () => {
  const identities = identitiesFrom([ownAccount], false);
  const incomingRow = sentRow({
    sender: "To: Sales Support",
    sender_detail: "sales@vendor.example",
    to: [{ name: "Alex Demo", email: "alex@demo.mxr.local" }],
  });
  render(
    <AccountIdentitiesContext.Provider value={identities}>
      <ul>
        <MailboxRow
          row={incomingRow}
          domId="row-4"
          selected={false}
          position={1}
          setSize={1}
          lit={false}
          via="key"
          selecting={false}
          sentLens={false}
          onOpen={() => undefined}
          onToggleSelection={() => undefined}
          onQuickAction={() => undefined}
        />
      </ul>
    </AccountIdentitiesContext.Provider>,
  );

  expect(screen.getByText("To: Sales Support")).toBeVisible();
  expect(screen.getByText("TS")).toBeInTheDocument();
  expect(screen.queryByText("SS")).toBeNull();
});
