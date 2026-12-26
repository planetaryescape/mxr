/* @vitest-environment jsdom */

import { act, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { toast } from "sonner";

import { Toaster } from "@/components/ui/sonner";

import type { DesktopApp } from "./desktopApp";
import { DOWNLOAD_EVENT, sayDownloaded, sayDownloading, useDownloadReports } from "./downloads";

beforeEach(() => {
  vi.stubGlobal("matchMedia", () => ({ matches: false, addEventListener: () => {} }));
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      disconnect() {}
    },
  );
});
afterEach(async () => {
  toast.dismiss();
  await waitFor(() => {
    if (document.querySelector("[data-sonner-toast]")) throw new Error("A toast is still open");
  });
  vi.unstubAllGlobals();
  delete window.mxrDesktop;
});

function App() {
  useDownloadReports();
  return <Toaster />;
}

const report = (name: string, outcome: string) =>
  act(() => {
    window.dispatchEvent(new CustomEvent(DOWNLOAD_EVENT, { detail: { name, outcome } }));
  });

const download = () =>
  act(() => {
    sayDownloading("report.pdf");
    sayDownloaded("report.pdf", "download");
  });

const shell: DesktopApp = {
  platform: "macos",
  version: "1.0.0",
  reportsDownloads: true,
  getShortcut: async () => null,
  setShortcut: async () => null,
  refreshBadge: () => {},
};

test("the desktop app says a file is saved only when it is", async () => {
  window.mxrDesktop = shell;
  render(<App />);
  download();
  expect(await screen.findByText("Downloading…")).toBeVisible();
  expect(screen.queryByText("Attachment downloaded")).toBeNull();
  report("report (2).pdf", "saved");
  expect(await screen.findByText("Attachment downloaded")).toBeVisible();
  expect(screen.getByText("report (2).pdf is in Downloads")).toBeVisible();
});

test.each([
  ["failed", /^report\.pdf isn't in Downloads\. Check that the folder has room/],
  ["no-folder", /^report\.pdf was not saved\. mxr can't find or make your Downloads folder/],
])("a download that ends as %s names the file", async (outcome, text) => {
  window.mxrDesktop = shell;
  render(<App />);
  download();
  report("report.pdf", outcome);
  expect(await screen.findByText("Download failed")).toBeVisible();
  expect(screen.getAllByText(text)[0]).toBeVisible();
  expect(screen.queryByText("Downloading…")).toBeNull();
});

test("a saved export has its own message, so this one stays quiet", async () => {
  window.mxrDesktop = shell;
  render(<App />);
  report("mxr-records.csv", "saved");
  act(() => void toast.info("Exported"));
  await screen.findByText("Exported");
  expect(screen.queryByText("Attachment downloaded")).toBeNull();
});

test("a browser shows its own progress, so mxr says it at the end", async () => {
  render(<App />);
  download();
  expect(await screen.findByText("Attachment downloaded")).toBeVisible();
});
