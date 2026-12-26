/* @vitest-environment jsdom */

import { act, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { toast } from "sonner";

import { Toaster } from "@/components/ui/sonner";

import { ATTACHMENT_TOAST_ID, DOWNLOAD_FAILED_EVENT, useFailedDownloads } from "./failedDownload";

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
});

function App() {
  useFailedDownloads();
  return <Toaster />;
}

test("a file that was not saved takes back the message that it was", async () => {
  render(<App />);
  act(() => void toast.success("Attachment downloaded", { id: ATTACHMENT_TOAST_ID }));
  await screen.findByText("Attachment downloaded");
  act(() => {
    window.dispatchEvent(new CustomEvent(DOWNLOAD_FAILED_EVENT, { detail: "report.pdf" }));
  });
  expect(await screen.findByText("Download failed")).toBeVisible();
  expect(screen.queryByText("Attachment downloaded")).toBeNull();
});
