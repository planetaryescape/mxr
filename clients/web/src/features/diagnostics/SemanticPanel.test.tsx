import { render, screen } from "@testing-library/react";
import { describe, expect, test } from "vitest";

import type { SemanticStatusSnapshot } from "./api";
import { SemanticPanel } from "./SemanticPanel";

function show(runtime: SemanticStatusSnapshot["runtime"]) {
  render(
    <SemanticPanel
      status={{ enabled: true, active_profile: "bge-small-en-v1.5", profiles: [], runtime }}
      loading={false}
      pending={false}
      onSetEnabled={() => undefined}
    />,
  );
}

describe("SemanticPanel", () => {
  test("says when the battery slows indexing", () => {
    show({ queue_depth: 4, power_saving: "slower" });
    expect(
      screen.getByText(
        "On. 4 emails still to prepare. Slower while the computer runs on its battery.",
      ),
    ).toBeInTheDocument();
  });

  test("says when a low battery pauses indexing", () => {
    show({ queue_depth: 4, power_saving: "paused" });
    expect(
      screen.getByText(
        "On. 4 emails still to prepare. Paused until the computer is plugged in, because its battery is low.",
      ),
    ).toBeInTheDocument();
  });

  test("shows no indexing speed on mains power", () => {
    show({ queue_depth: 4, power_saving: null });
    expect(screen.getByText("On. 4 emails still to prepare.")).toBeInTheDocument();
  });
});
