import { expect, test, type Page } from "@playwright/test";

import { archiveViaBridge } from "./helpers/archive";
import { freshReplyRequest } from "./helpers/reply-request";
import { bridge, openApp } from "./helpers/state";

test.use({ viewport: { width: 1440, height: 900 } });

interface Row {
  topics: { thread_id: string }[];
}

interface MessagesAnswer {
  messages: { your_turn: Row[]; pinned: Row[]; recent: Row[]; quiet: Row[] };
}

async function needsAttention(page: Page, thread: string): Promise<boolean> {
  const { messages } = await bridge<MessagesAnswer>(page, "/api/v1/mail/people?limit=500");
  return [...messages.your_turn, ...messages.pinned, ...messages.recent, ...messages.quiet].some(
    (row) => row.topics.some((topic) => topic.thread_id === thread),
  );
}

test("done in Messages takes the conversation out of attention, and u brings it back", async ({
  page,
}) => {
  const { person, thread, messageIds } = await freshReplyRequest(page);
  try {
    const keysReady = page.waitForResponse(
      (response) => response.url().includes("/api/v1/platform/keymap"),
      { timeout: 20_000 },
    );
    await openApp(page, `/messages?person=${encodeURIComponent(person)}&topic=${thread}`);
    await keysReady;
    await expect(page.getByTestId("conversation")).toBeVisible();
    expect(await needsAttention(page, thread)).toBe(true);

    await page.keyboard.press("e");
    await expect.poll(() => needsAttention(page, thread), { timeout: 15_000 }).toBe(false);

    await page.keyboard.press("u");
    await expect.poll(() => needsAttention(page, thread), { timeout: 15_000 }).toBe(true);
  } finally {
    await archiveViaBridge(page, messageIds);
  }
});

test("moving through Messages opens nothing until Enter, and Esc closes it again", async ({
  page,
}) => {
  const { messageIds } = await freshReplyRequest(page);
  try {
    await openApp(page, "/messages");
    const conversation = page.getByTestId("person-page");
    await expect(page.locator("[data-row-id]").first()).toBeVisible();
    await expect(conversation).toBeHidden();
    await page.keyboard.press("j");
    await expect(page).toHaveURL(/person=/);
    await expect(conversation).toBeHidden();
    await page.keyboard.press("Enter");
    await expect(conversation).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(conversation).toBeHidden();
    await page.keyboard.press("k");
    await expect(conversation).toBeHidden();
  } finally {
    await archiveViaBridge(page, messageIds);
  }
});
