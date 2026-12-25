import { expect, test } from "vitest";

import { usualAccountId } from "./usualAccount";

const account = (account_id: string, enabled: boolean, is_default: boolean) => ({
  account_id,
  enabled,
  is_default,
});

test("the account you are looking at comes before the default one", () => {
  const accounts = [account("first", true, false), account("main", true, true)];
  expect(usualAccountId(accounts)).toBe("main");
  expect(usualAccountId(accounts, "first")).toBe("first");
  expect(usualAccountId(accounts, "removed")).toBe("main");
});

test("a paused account is used only when there is no other", () => {
  const paused = account("paused", false, true);
  expect(usualAccountId([paused, account("on", true, false)])).toBe("on");
  expect(usualAccountId([paused])).toBe("paused");
  expect(usualAccountId([])).toBeNull();
});
