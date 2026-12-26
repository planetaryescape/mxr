import { expect, test } from "@playwright/test";

import type { ArchiveOperation } from "./helpers/archive";
import {
  expectCursorOn,
  mailList,
  openList,
  pressSequence,
  reader,
  renderedRowIds,
  rowById,
  stableRowName,
} from "./helpers/mail";

test.use({ viewport: { width: 1440, height: 900 } });

test("keyboard-only triage: open, archive-and-advance, find it in All Mail, undo", async ({
  page,
}) => {
  await openList(page, "/m/inbox");
  const [first, second] = await renderedRowIds(page);
  expect(first && second).toBeTruthy();
  await expectCursorOn(page, first!);

  await page.keyboard.press("Enter");
  await expect(page).toHaveURL(/\/m\/inbox\/[^/]+$/);
  const openedUrl = page.url();
  await expect(reader(page)).toHaveAttribute("data-active-pane", "true");
  const archivedName = stableRowName((await rowById(page, first!).getAttribute("aria-label"))!);

  const reviewResponse = page.waitForResponse((response) =>
    response.url().endsWith("/archive-operations/preview"),
  );
  const submitResponse = page.waitForResponse((response) =>
    response.url().endsWith("/archive-operations/submit"),
  );
  await page.keyboard.press("e");
  const review = await reviewResponse;
  expect(review.ok(), await review.text()).toBe(true);
  // SAFETY: this preview response is produced by the typed Archive OpenAPI route.
  const reviewed = (await review.json()) as { operation: ArchiveOperation };
  const submission = await submitResponse;
  expect(submission.ok(), await submission.text()).toBe(true);
  // SAFETY: the request is emitted by the Archive client with the generated submit DTO.
  const submitted = submission.request().postDataJSON() as {
    identity: ArchiveOperation["identity"];
    review_id: string;
    mutation: { message_ids: string[] };
  };
  expect(submitted.identity).toEqual(reviewed.operation.identity);
  expect(submitted.review_id).toBe(reviewed.operation.review_id);
  expect(submitted.mutation.message_ids).toEqual(
    reviewed.operation.items.map((item) => item.message_id),
  );

  await expect(page).not.toHaveURL(openedUrl);
  await expect(page).toHaveURL(/\/m\/inbox\/[^/]+$/);
  await expect(rowById(page, first!)).toHaveCount(0);
  await expect(page.getByText(/^Archived: /)).toBeVisible();

  await pressSequence(page, "g", "a");
  await expect(page).toHaveURL(/\/m\/archive$/);
  await expect(
    mailList(page)
      .getByRole("option", { name: conversationPattern(archivedName) })
      .first(),
  ).toBeVisible();

  await pressSequence(page, "g", "i");
  await expect(page).toHaveURL(/\/m\/inbox$/);
  await expect(rowById(page, first!)).toHaveCount(0);

  await page.keyboard.press("u");
  await expect(page.getByText(/^Undone$/)).toBeVisible({ timeout: 15_000 });
  await expect(rowById(page, first!)).toBeVisible();
});

test("an email opened from a search for unread mail stays open after it is read", async ({
  page,
}) => {
  await openList(page, "/search?q=is%3Aunread");
  const [first, second] = await renderedRowIds(page);
  expect(first && second).toBeTruthy();
  const readSent = page.waitForResponse((response) => response.url().endsWith("/mutations/read"));
  await page.keyboard.press("Enter");
  await expect(page).toHaveURL(/\/search\/[^/?]+\?/);
  const openedUrl = page.url();
  expect((await readSent).ok()).toBe(true);
  const searched = await page.waitForResponse(
    (response) => response.url().includes("/api/v1/mail/search?") && response.ok(),
  );
  // SAFETY: the bridge answers this path with the typed search response.
  const answer = (await searched.json()) as { groups: { rows: { thread_id: string }[] }[] };
  const found = answer.groups.flatMap((group) => group.rows.map((row) => row.thread_id));
  expect(found).not.toContain(decodeURIComponent(new URL(openedUrl).pathname.split("/").at(-1)!));

  await expect(rowById(page, first!)).toBeVisible();
  expect(page.url()).toBe(openedUrl);
  await page.keyboard.press("e");
  await expect(rowById(page, first!)).toHaveCount(0);
  await expect(page).not.toHaveURL(openedUrl);
  await expect(page).toHaveURL(/\/search\/[^/?]+\?/);
});

function conversationPattern(stableName: string): RegExp {
  const parts = stableName.split(", ");
  const subject = parts.pop()!.replace(/^Re: /, "");
  const escape = (value: string) => value.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  return new RegExp(`${escape(parts.join(", "))}, (Re: )?${escape(subject)},`);
}
