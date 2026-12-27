import { describe, expect, test, vi } from "vitest";

import { WebRequestCoordinator } from "./requestCoordinator";

describe("WebRequestCoordinator", () => {
  test("serializes mutations", async () => {
    const coordinator = new WebRequestCoordinator();
    const order: string[] = [];
    const first = coordinator.enqueueMutation(async () => {
      order.push("first:start");
      await Promise.resolve();
      order.push("first:end");
    });
    const second = coordinator.enqueueMutation(async () => {
      order.push("second");
    });

    await Promise.all([first, second]);

    expect(order).toEqual(["first:start", "first:end", "second"]);
  });
});

function leavingIsHeld(): boolean {
  const event = new Event("beforeunload", { cancelable: true });
  window.dispatchEvent(event);
  return event.defaultPrevented;
}

test("a reload warns while a change still waits for its turn, and not after", async () => {
  const coordinator = new WebRequestCoordinator();
  let finishFirst: (() => void) | undefined;
  const first = coordinator.enqueueMutation(
    () =>
      new Promise<void>((resolve) => {
        finishFirst = resolve;
      }),
  );
  await vi.waitFor(() => expect(leavingIsHeld()).toBe(false));

  const second = coordinator.enqueueMutation(async () => {});
  expect(leavingIsHeld()).toBe(true);
  finishFirst?.();
  await Promise.all([first, second]);
  expect(leavingIsHeld()).toBe(false);
});
