import assert from "node:assert/strict";
import { test } from "vitest";
import { checkJourneys } from "./check-e2e-journeys.mjs";

test("the main suite registers each journey and excludes the performance gate", () => {
  checkJourneys({ "send.spec.ts": "send", "connect.test.mjs": "connect" }, [
    "speed.spec.ts",
    "send.spec.ts",
    "connect.test.mjs",
  ]);
  assert.throws(() => checkJourneys({}, ["send.spec.ts"]), /Register each E2E spec/);
  assert.throws(() => checkJourneys({ "send.spec.ts": "send" }, []), /Register each E2E spec/);
});

test("a capability has one spec and milestone specs cannot enter the registry", () => {
  assert.throws(
    () => checkJourneys({ "send.spec.ts": "send", "extra.spec.ts": "send" }, []),
    /Duplicate E2E capability: send/,
  );
  for (const name of ["w6-send", "milestone-send", "spike-send"]) {
    assert.throws(() => checkJourneys({ [`${name}.spec.ts`]: "send" }, []), /Temporary E2E spec/);
  }
});
