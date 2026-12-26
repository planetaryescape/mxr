import { useEffect } from "react";
import { toast } from "sonner";

import { TOAST_DURATION_MS } from "@/components/ui/sonner";

import { desktopApp } from "./desktopApp";

const ATTACHMENT_TOAST_ID = "attachment";
export const DOWNLOAD_EVENT = "mxr:download";

let expected = 0;

export function sayDownloading(filename: string): void {
  if (!desktopApp()?.reportsDownloads) return;
  toast.loading("Downloading…", { id: ATTACHMENT_TOAST_ID, description: filename });
}

export function sayDownloaded(filename: string, tried: "open" | "download"): void {
  if (desktopApp()?.reportsDownloads) {
    expected += 1;
    return;
  }
  saved(tried === "open" ? `${filename} · open it from Downloads` : filename);
}

export function sayOpening(filename: string): void {
  succeed("Opening attachment", filename);
}

export function sayDownloadFailed(title: "Open failed" | "Download failed", detail: string): void {
  toast.error(title, { id: ATTACHMENT_TOAST_ID, description: detail, duration: Infinity });
}

function succeed(title: string, description: string): void {
  toast.success(title, { id: ATTACHMENT_TOAST_ID, description, duration: TOAST_DURATION_MS });
}

function saved(description: string): void {
  succeed("Attachment downloaded", description);
}

interface DownloadReport {
  name: string;
  outcome: "saved" | "failed" | "no-folder";
}

function isReport(detail: unknown): detail is DownloadReport {
  return (
    typeof detail === "object" &&
    detail !== null &&
    "name" in detail &&
    typeof detail.name === "string" &&
    "outcome" in detail &&
    (detail.outcome === "saved" || detail.outcome === "failed" || detail.outcome === "no-folder")
  );
}

export function useDownloadReports(): void {
  useEffect(() => {
    const say = (event: Event) => {
      if (!(event instanceof CustomEvent) || !isReport(event.detail)) return;
      const { name, outcome } = event.detail;
      const file = name || "The file";
      const wasExpected = expected > 0;
      if (wasExpected) expected -= 1;
      if (outcome === "saved") {
        if (wasExpected) saved(`${file} is in Downloads`);
      } else if (outcome === "no-folder") {
        sayDownloadFailed(
          "Download failed",
          `${file} was not saved. mxr can't find or make your Downloads folder.`,
        );
      } else {
        sayDownloadFailed(
          "Download failed",
          `${file} isn't in Downloads. Check that the folder has room and that mxr may use it, then try again.`,
        );
      }
    };
    window.addEventListener(DOWNLOAD_EVENT, say);
    return () => window.removeEventListener(DOWNLOAD_EVENT, say);
  }, []);
}
