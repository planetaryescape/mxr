import { QueryClient } from "@tanstack/react-query";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";

import { DaemonUnavailableError } from "@/api/client";
import { OfflineBanner } from "@/components/OfflineBanner";
import { PageError } from "@/components/PageParts";
import {
  probeDaemon,
  resetDaemonAvailabilityForTest,
  startDaemonAvailability,
} from "@/lib/daemonAvailability";
import { setToken } from "@/lib/tokenStorage";

import type { DesktopApp, StartAnswer } from "./desktopApp";

let mxrRuns = false;
let stop: () => void;

class SilentSocket extends EventTarget {
  readyState = 0;
  close(): void {}
  send(): void {}
}

function insideTheApp(startMxr?: DesktopApp["startMxr"]): void {
  window.mxrDesktop = {
    platform: "macos",
    version: "1",
    getShortcut: async () => null,
    setShortcut: async () => null,
    refreshBadge: () => undefined,
    startMxr,
  };
}

async function showStoppedBanner(): Promise<HTMLElement> {
  render(<OfflineBanner />);
  await probeDaemon();
  return screen.findByRole("status");
}

beforeEach(() => {
  mxrRuns = false;
  setToken("test-token");
  vi.stubGlobal("WebSocket", SilentSocket);
  vi.stubGlobal("fetch", async () => {
    if (!mxrRuns) throw new TypeError("Failed to fetch");
    return new Response("{}", { status: 200 });
  });
  resetDaemonAvailabilityForTest();
  stop = startDaemonAvailability(new QueryClient());
});

afterEach(() => {
  stop();
  resetDaemonAvailabilityForTest();
  vi.unstubAllGlobals();
  delete window.mxrDesktop;
});

test("in the Mac app, two clicks start mxr once and the strip goes when it answers", async () => {
  const answers: Array<(value: StartAnswer) => void> = [];
  const startMxr = vi.fn<() => Promise<StartAnswer>>(
    () => new Promise((resolve) => answers.push(resolve)),
  );
  insideTheApp(startMxr);
  const strip = await showStoppedBanner();
  expect(strip).not.toHaveTextContent("terminal");
  expect(screen.getAllByRole("button")).toHaveLength(1);

  const button = screen.getByRole("button", { name: "Start mxr" });
  fireEvent.click(button);
  fireEvent.click(button);
  expect(screen.getByRole("button", { name: "Starting mxr…" })).toBeDisabled();
  expect(startMxr).toHaveBeenCalledTimes(1);

  mxrRuns = true;
  answers[0]!({ problem: null });
  await waitFor(() => expect(screen.queryByRole("status")).toBeNull());
});

test("a failed start says what to do and can be tried again", async () => {
  const startMxr = vi.fn<() => Promise<StartAnswer>>(async () => ({ problem: "missing" }));
  insideTheApp(startMxr);
  const strip = await showStoppedBanner();
  fireEvent.click(screen.getByRole("button", { name: "Start mxr" }));

  const again = await screen.findByRole("button", { name: "Try again" });
  expect(again).toBeEnabled();
  expect(strip).toHaveTextContent("install the latest Mac app");

  startMxr.mockImplementation(async () => {
    mxrRuns = true;
    return { problem: null };
  });
  fireEvent.click(again);
  await waitFor(() => expect(screen.queryByRole("status")).toBeNull());
  expect(startMxr).toHaveBeenCalledTimes(2);

  mxrRuns = false;
  await probeDaemon();
  expect(await screen.findByRole("button", { name: "Start mxr" })).toBeEnabled();
  expect(screen.getByRole("status")).not.toHaveTextContent("install the latest Mac app");
});

test("unsaved text that cannot follow to a new address is named before you leave it", async () => {
  insideTheApp(async () => ({ problem: "unsaved" }));
  const strip = await showStoppedBanner();
  fireEvent.click(screen.getByRole("button", { name: "Start mxr" }));
  expect(await screen.findByRole("button", { name: "Leave and open mxr" })).toBeEnabled();
  expect(strip).toHaveTextContent("copy them before you leave");
});

test("a browser and an older Mac app keep the command to copy", async () => {
  const strip = await showStoppedBanner();
  expect(strip).toHaveTextContent("mxr restart");
  expect(screen.getByRole("button", { name: "Copy start command" })).toBeVisible();
  insideTheApp();
  render(<OfflineBanner />);
  expect(screen.queryByRole("button", { name: "Start mxr" })).toBeNull();
});

test("mxr on another computer has no start button", async () => {
  insideTheApp(async () => ({ problem: null }));
  window.localStorage.setItem("mxr.bridgeUrl", "https://mail.example.test");
  const strip = await showStoppedBanner();
  expect(strip).toHaveTextContent("mxr isn't answering");
  expect(screen.queryByRole("button")).toBeNull();
});

test("a page that failed to load starts mxr and loads again", async () => {
  mxrRuns = true;
  insideTheApp(async () => ({ problem: null }));
  const onRetry = vi.fn<() => void>();
  render(
    <PageError error={new DaemonUnavailableError()} onRetry={onRetry} onBack={() => undefined} />,
  );
  fireEvent.click(screen.getByRole("button", { name: "Start mxr" }));
  await waitFor(() => expect(onRetry).toHaveBeenCalledTimes(1));
});
