import { expect, test } from "vitest";

import { liftAbove } from "./toastPlacement";

const view = { left: 56, width: 1024, height: 768, top: 60, bottom: 40 };

test("a toast over the letter's controls moves up until it clears them", () => {
  const controls = { left: 288, right: 1008, top: 660, bottom: 752 };
  const lift = liftAbove("bottom-left", controls, view);
  expect(lift).not.toBeNull();
  expect(view.height - lift!).toBeLessThan(controls.top);
});

test("a toast beside the letter, or with no letter open, stays in its corner", () => {
  const beside = { left: 720, right: 1424, top: 792, bottom: 884 };
  expect(liftAbove("bottom-left", beside, { ...view, width: 1440, height: 900 })).toBeNull();
  expect(liftAbove("bottom-left", null, view)).toBeNull();
});
