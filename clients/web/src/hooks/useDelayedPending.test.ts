import { act, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { PENDING_DELAY_MS, PENDING_MINIMUM_MS, useDelayedPending } from "./useDelayedPending";

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

function setup(pending: boolean) {
  return renderHook(({ loading }) => useDelayedPending(loading), {
    initialProps: { loading: pending },
  });
}

describe("useDelayedPending", () => {
  it("shows the skeleton after 150 ms and holds it long enough not to flash", () => {
    const { result, rerender } = setup(true);
    act(() => vi.advanceTimersByTime(PENDING_DELAY_MS));
    expect(result.current).toBe("skeleton");
    act(() => vi.advanceTimersByTime(50));
    rerender({ loading: false });
    expect(result.current).toBe("skeleton");
    act(() => vi.advanceTimersByTime(PENDING_MINIMUM_MS - 51));
    expect(result.current).toBe("skeleton");
    act(() => vi.advanceTimersByTime(1));
    expect(result.current).toBe("ready");
  });
});
