const { AssertionError } = require("node:assert");
const { setTimeout: delay } = require("node:timers/promises");
const { act } = require("react-test-renderer");

exports.waitForView = async (check) => {
  const deadline = performance.now() + 3000;
  for (;;) {
    await act(() => delay(10));
    try {
      check();
      return;
    } catch (error) {
      if (!(error instanceof AssertionError) || performance.now() >= deadline) throw error;
    }
  }
};
