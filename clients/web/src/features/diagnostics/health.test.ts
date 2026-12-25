import { expect, test } from "vitest";

import { describeHealth } from "./health";

const row = (patch: Record<string, unknown> = {}) => ({
  account_id: "a1",
  account_name: "Work",
  healthy: true,
  last_success_at: new Date().toISOString(),
  ...patch,
});

test("healthy only when every account syncs and nothing is degraded", () => {
  expect(describeHealth({ sync_statuses: [row()] }, false).tone).toBe("ok");
  expect(describeHealth({ sync_statuses: [row()], degraded: true }, false).tone).toBe("warn");
  expect(describeHealth({ sync_statuses: [row()], repair_required: true }, false).tone).toBe(
    "warn",
  );
});

test("names the account that can't get mail, unless it is trying now", () => {
  const failing = describeHealth(
    { sync_statuses: [row(), row({ healthy: false, account_name: "Home" })] },
    false,
  );
  expect(failing.tone).toBe("warn");
  expect(failing.sentence).toContain("Home");
  expect(failing.sentence).not.toContain("Work");
  expect(
    describeHealth({ sync_statuses: [row({ healthy: false, sync_in_progress: true })] }, false)
      .tone,
  ).toBe("ok");
});

test("never claims health it can't see", () => {
  expect(describeHealth(undefined, false).tone).toBe("unknown");
  expect(describeHealth(undefined, true).tone).toBe("warn");
});
