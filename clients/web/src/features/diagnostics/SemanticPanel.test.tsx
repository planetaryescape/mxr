import { render, screen } from "@testing-library/react";
import { describe, expect, test } from "vitest";

import type { SemanticStatusSnapshot } from "./api";
import { SemanticPanel } from "./SemanticPanel";

const nothing = () => undefined;

function show(runtime: SemanticStatusSnapshot["runtime"]) {
  render(
    <SemanticPanel
      status={{ enabled: true, active_profile: "bge-small-en-v1.5", profiles: [], runtime }}
      loading={false}
      enablePending={false}
      backfillPending={false}
      reindexPending={false}
      installPending={false}
      usePending={false}
      onSetEnabled={nothing}
      onBackfill={nothing}
      onReindex={nothing}
      onInstall={nothing}
      onUse={nothing}
    />,
  );
}

describe("SemanticPanel", () => {
  test("says when the battery slows indexing", () => {
    show({ queue_depth: 4, power_saving: "slower" });
    expect(screen.getByText("Slower while the computer runs on its battery.")).toBeInTheDocument();
  });

  test("says when a low battery pauses indexing", () => {
    show({ queue_depth: 4, power_saving: "paused" });
    expect(
      screen.getByText("Paused until the computer is plugged in, because its battery is low."),
    ).toBeInTheDocument();
  });

  test("shows no indexing speed on mains power", () => {
    show({ queue_depth: 4, power_saving: null });
    expect(screen.queryByText("Indexing")).not.toBeInTheDocument();
  });
});
