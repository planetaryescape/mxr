import { rmSync } from "node:fs";
import { join } from "node:path";

import { expect, test, type Page } from "@playwright/test";

import type { ArchiveOperation } from "./helpers/archive";
import { cursorTo, mailRows, openList } from "./helpers/mail";
import { bridge, readE2EState } from "./helpers/state";
import { deliver, rejectMutationFor } from "./helpers/spool";

test.use({ viewport: { width: 1440, height: 900 } });

test("Select all in search archives every message of the conversations it counts", async ({
  page,
}) => {
  const word = `sweep${Date.now()}`;
  const delivered = ["one", "two"].flatMap((name) => [
    deliver({
      from: `${name}@example.test`,
      subject: `${word} ${name}`,
      body: "The first message names the search word.",
      thread: `${word}-${name}`,
    }),
    deliver({
      from: `${name}@example.test`,
      subject: `Re: ${name}`,
      body: "The reply does not name it.",
      thread: `${word}-${name}`,
    }),
  ]);
  try {
    await bridge(page, "/api/v1/mail/sync", {});
    const query = `/api/v1/mail/search?q=${word}&scope=threads`;
    await expect
      .poll(async () => (await searchRows(page, query)).map((row) => row.message_ids.length), {
        timeout: 15_000,
      })
      .toEqual([2, 2]);
    const named = (await searchRows(page, query)).flatMap((row) => row.message_ids);

    await openList(page, `/search?q=${word}`);
    await page.getByRole("button", { name: /Select all results/ }).click();
    await expect(page.getByText("All 2 selected")).toBeVisible();
    const late = deliver({
      from: "late@example.test",
      subject: `${word} late`,
      body: "This arrives after the selection.",
    });
    delivered.push(late);
    await bridge(page, "/api/v1/mail/sync", {});

    const submit = page.waitForRequest((request) =>
      request.url().endsWith("/archive-operations/submit"),
    );
    await page.getByRole("button", { name: "Archive", exact: true }).click();
    // SAFETY: the request is emitted by the Archive client with the generated submit DTO.
    const sent = (await submit).postDataJSON() as { mutation: { message_ids: string[] } };
    expect(sent.mutation.message_ids.toSorted()).toEqual(named.toSorted());
    await expect(page.getByText("Archived 4 messages")).toBeVisible({ timeout: 15_000 });

    await expect
      .poll(async () => (await inboxIds(page)).filter((id) => named.includes(id)), {
        timeout: 15_000,
      })
      .toEqual([]);
    await page.keyboard.press("u");
    await expect(page.getByText(/^Undone$/).first()).toBeVisible({ timeout: 15_000 });
  } finally {
    for (const name of delivered) {
      rmSync(join(readE2EState().runtimeDir, "spool", `${name}.msg`), { force: true });
    }
  }
});

interface MailGroups {
  groups: { rows: { id: string; message_ids: string[] }[] }[];
}

async function inboxIds(page: Page): Promise<string[]> {
  const inbox = await bridge<{ mailbox: MailGroups }>(
    page,
    "/api/v1/mail/mailbox?lens_kind=inbox&view=messages&limit=200&offset=0",
  );
  return inbox.mailbox.groups.flatMap((group) => group.rows).map((row) => row.id);
}

async function searchRows(page: Page, query: string) {
  const { groups } = await bridge<MailGroups>(page, query);
  return groups.flatMap((group) => group.rows);
}

test("a provider rejection in a multi-message Archive keeps Undo for the completed item", async ({
  page,
}) => {
  const rejectedName = `archive-reject-${Date.now()}`;
  const completedName = `archive-complete-${Date.now()}`;
  const rejectedFileName = deliver({
    from: "archive-reject@example.test",
    subject: rejectedName,
    body: "This rejected Archive fixture has readable text for the reader.",
  });
  const completedFileName = deliver({
    from: "archive-complete@example.test",
    subject: completedName,
    body: "This completed Archive fixture has readable text for the reader.",
  });
  const rejectedProviderId = `spool-${rejectedFileName}`;
  const completedProviderId = `spool-${completedFileName}`;
  const removeRejection = rejectMutationFor(rejectedProviderId);
  const cleanup = () => {
    removeRejection();
    rmSync(join(readE2EState().runtimeDir, "spool", `${rejectedFileName}.msg`), {
      force: true,
    });
    rmSync(join(readE2EState().runtimeDir, "spool", `${completedFileName}.msg`), {
      force: true,
    });
  };
  try {
    await bridge(page, "/api/v1/mail/sync", {});
    await openList(page, "/m/inbox");
    await expect(mailRows(page).filter({ hasText: rejectedName })).toBeVisible();
    await expect(mailRows(page).filter({ hasText: completedName })).toBeVisible();
    await page.getByTestId("mailbox-list").focus();
    await page.keyboard.press("Home");
    await cursorTo(page, (label) => label.includes(rejectedName));
    await page.keyboard.press("x");
    await page.keyboard.press("Home");
    await cursorTo(page, (label) => label.includes(completedName));
    await page.keyboard.press("x");

    await page.keyboard.press("e");
    await expect(page.getByText(/^1 message did not change\./).first()).toBeVisible();

    let receipt: ArchiveOperation | undefined;
    await expect
      .poll(async () => {
        const retained = await page.evaluate(() =>
          Array.from({ length: localStorage.length }, (_, index) => localStorage.key(index))
            .filter((key): key is string => key?.startsWith("mxr.archive.operation.") ?? false)
            .flatMap((key) => {
              const value = localStorage.getItem(key);
              if (!value) return [];
              // SAFETY: the client retained this receipt from its validated Archive API response.
              return [JSON.parse(value) as ArchiveOperation];
            }),
        );
        receipt = retained.find((operation) =>
          operation.items.some((item) => item.provider_id === rejectedProviderId),
        );
        return receipt?.items.length;
      })
      .toBe(2);
    expect(receipt?.items.map((item) => [item.provider_id, item.state])).toEqual(
      expect.arrayContaining([
        [rejectedProviderId, "not_executed"],
        [completedProviderId, "completed"],
      ]),
    );
    expect(receipt?.undo_available).toBe(true);

    await page.keyboard.press("u");
    await expect(page.getByText(/^Undone$/).first()).toBeVisible({ timeout: 15_000 });
    await expect
      .poll(async () => {
        const mailbox = await bridge<{ mailbox: { groups: { rows: { subject: string }[] }[] } }>(
          page,
          "/api/v1/mail/mailbox?lens_kind=inbox&view=threads&limit=200&offset=0",
        );
        return mailbox.mailbox.groups.flatMap((group) => group.rows).map((row) => row.subject);
      })
      .toEqual(expect.arrayContaining([rejectedName, completedName]));
  } finally {
    cleanup();
  }
});
