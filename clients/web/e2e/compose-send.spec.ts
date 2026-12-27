import { expect, test, type Page } from "@playwright/test";

import { mailRows, openList, reader } from "./helpers/mail";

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

test("a forward with a note goes out from Rich text", async ({ page }) => {
  test.setTimeout(60_000);
  const note = `e2e-note-${Date.now().toString(36)}`;
  await page.addInitScript(() => {
    localStorage.setItem(
      "mxr.uiPrefs",
      JSON.stringify({ state: { composeEditor: "tiptap", undoSendSeconds: 3 }, version: 8 }),
    );
  });
  await openList(page, "/m/inbox");
  await mailRows(page)
    .filter({ hasText: /Acme Login/ })
    .first()
    .click();
  await expect(reader(page).getByRole("button", { name: /^Forward/ })).toBeVisible();

  await page.keyboard.press("f");
  const letter = page.locator("[data-compose-surface]");
  const body = letter.getByRole("textbox", { name: "Message body" });
  await expect(body).toContainText("Forwarded message");
  await expect(letter.getByRole("combobox", { name: "To" })).toBeFocused();
  await page.keyboard.type("alice@example.com");
  await page.keyboard.press("Enter");
  await body.getByText("Forwarded message").click();
  const saved = page.waitForResponse(
    (response) =>
      response.url().endsWith("/api/v1/mail/compose/session/update") &&
      (response.request().postData() ?? "").includes(note),
  );
  await page.keyboard.type(note);
  expect((await saved).ok()).toBe(true);

  const sent = page.waitForResponse("**/api/v1/mail/compose/session/send", { timeout: 30_000 });
  await page.keyboard.press("ControlOrMeta+Enter");
  expect((await sent).ok()).toBe(true);
  await expect(letter).toHaveCount(0);
});

test("a saved forward opens from Drafts with its note, and goes out", async ({ page }) => {
  test.setTimeout(60_000);
  const note = `e2e-saved-${Date.now().toString(36)}`;
  await page.addInitScript(() => {
    localStorage.setItem(
      "mxr.uiPrefs",
      JSON.stringify({ state: { undoSendSeconds: 3 }, version: 8 }),
    );
  });
  await openList(page, "/m/inbox");
  await mailRows(page)
    .filter({ hasText: /Acme Login/ })
    .first()
    .click();
  await expect(reader(page).getByRole("button", { name: /^Forward/ })).toBeVisible();

  await page.keyboard.press("f");
  const letter = page.locator("[data-compose-surface]");
  const body = letter.getByRole("textbox", { name: "Message body" });
  await expect(letter.getByRole("combobox", { name: "To" })).toBeFocused();
  await page.keyboard.type("alice@example.com");
  await page.keyboard.press("Enter");
  await letter.getByRole("textbox", { name: "Subject" }).fill(note);
  await body.focus();
  await page.keyboard.press("ControlOrMeta+Home");
  await page.keyboard.type(`${note}\n\n`);
  await page.keyboard.press("Escape");
  await expect(letter).toHaveCount(0);

  await page.goto("/drafts");
  await page.getByText(note).first().click();
  await expect(body).toContainText(note);
  await expect(body).toContainText("Forwarded message");
  const sent = page.waitForResponse("**/api/v1/mail/compose/session/send", { timeout: 30_000 });
  await page.keyboard.press("ControlOrMeta+Enter");
  expect((await sent).ok()).toBe(true);
  await expect(letter).toHaveCount(0);
});
