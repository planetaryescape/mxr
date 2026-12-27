import { expect, test, type Page } from "@playwright/test";

import { mailRows, openList } from "./helpers/mail";

function composer(page: Page) {
  return page.getByRole("dialog", { name: "New message" });
}

async function typeBody(page: Page, text: string) {
  await composer(page).locator(".cm-content").click();
  await page.keyboard.type(text);
}

test("a sent message appears in Sent after the undo window", async ({ page }) => {
  test.setTimeout(60_000);
  const subject = `e2e-send-${Date.now().toString(36)}`;
  await openList(page, "/m/inbox");

  await page.keyboard.press("c");
  await expect(composer(page)).toBeVisible();
  await expect(composer(page).locator(".cm-content")).toBeVisible();
  await expect(composer(page).getByRole("combobox", { name: "To" })).toBeFocused();
  await page.keyboard.type("alice@example.com");
  await page.keyboard.press("Enter");
  await page.keyboard.press("Tab");
  await page.keyboard.type(subject);
  await expect(composer(page).getByRole("textbox", { name: "Subject" })).toHaveValue(subject);
  await typeBody(page, "body from the e2e suite");

  const sendResponse = page.waitForResponse("**/api/v1/mail/compose/session/send", {
    timeout: 30_000,
  });
  await composer(page)
    .getByRole("button", { name: /^Send (⌘|Ctrl)/ })
    .click();
  await expect(page.getByText(/^Sending in \d+s/)).toBeVisible();
  await expect(page.getByText(/To alice@example\.com, from alex@demo\.mxr\.local/)).toBeVisible();
  expect((await sendResponse).ok()).toBe(true);
  await expect(composer(page)).toHaveCount(0);

  await page.keyboard.press("g");
  await page.keyboard.press("t");
  await expect(page).toHaveURL(/\/m\/sent$/);
  await expect(mailRows(page).filter({ hasText: subject })).toHaveCount(1);
});
