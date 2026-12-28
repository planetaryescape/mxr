import { useEffect } from "react";
import { toast } from "sonner";

import { TOAST_DURATION_MS } from "@/components/ui/sonner";

import { desktopApp } from "./desktopApp";

const PROGRESS_ID = "attachment";
export const DOWNLOAD_EVENT = "mxr:download";

let running = 0;
let waiting: string[] = [];
let together: string[] = [];

const failureId = (file: string) => `attachment-failed:${file}`;

export function sayDownloading(filename: string): void {
  if (!desktopApp()?.reportsDownloads) return;
  running += 1;
  toast.loading("Downloading…", { id: PROGRESS_ID, description: filename });
}

export function sayDownloaded(filename: string, tried: "open" | "download"): void {
  if (desktopApp()?.reportsDownloads) {
    waiting.push(filename);
    return;
  }
  saved(filename, filename, tried === "open" ? " · open it from Downloads" : "");
}

export function sayOpening(filename: string): void {
  running = Math.max(0, running - 1);
  forgetSaved();
  succeed("Opening attachment", filename);
}

export function sayDownloadFailed(
  title: "Open failed" | "Download failed",
  file: string,
  detail: string,
): void {
  running = Math.max(0, running - 1);
  if (running === 0 && together.length === 0) toast.dismiss(PROGRESS_ID);
  toast.error(title, { id: failureId(file), description: detail, duration: Infinity });
}

function succeed(title: string, description: string): void {
  toast.success(title, {
    id: PROGRESS_ID,
    description,
    duration: TOAST_DURATION_MS,
    onAutoClose: forgetSaved,
    onDismiss: forgetSaved,
  });
}

function forgetSaved(): void {
  together = [];
}

const MAX_NAMED_FILES = 2;
const MAX_LIST_CHARS = 80;

function summarizeFiles(files: readonly string[]): string {
  if (files.length <= 1) return files[0] ?? "";
  const firstTwo = files.slice(0, MAX_NAMED_FILES);
  const shown = firstTwo.join(", ").length > MAX_LIST_CHARS ? files.slice(0, 1) : firstTwo;
  const remaining = files.length - shown.length;
  if (remaining === 0) return shown.join(", ");
  return `${shown.join(", ")} and ${remaining} more`;
}

function saved(asked: string, file: string, place: string, places = ""): void {
  running = Math.max(0, running - 1);
  toast.dismiss(failureId(asked));
  together = [...together, file];
  if (together.length === 1) succeed("Attachment downloaded", `${file}${place}`);
  else succeed(`${together.length} attachments downloaded`, `${summarizeFiles(together)}${places}`);
}

function takeWaiting(file: string): string | undefined {
  const asked = file.replace(/ \(\d+\)(?=\.[^.]*$|$)/, "");
  const exact = waiting.findIndex((name) => name === file || name === asked);
  const at = Math.max(0, exact);
  const taken = waiting[at];
  waiting = waiting.filter((_, index) => index !== at);
  return taken;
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
      const asked = takeWaiting(name);
      if (outcome === "saved") {
        if (asked) saved(asked, file, " is in Downloads", " are in Downloads");
      } else if (outcome === "no-folder") {
        sayDownloadFailed(
          "Download failed",
          asked ?? file,
          `${file} was not saved. mxr can't find or make your Downloads folder.`,
        );
      } else {
        sayDownloadFailed(
          "Download failed",
          asked ?? file,
          `${file} isn't in Downloads. Check that the folder has room and that mxr may use it, then try again.`,
        );
      }
    };
    window.addEventListener(DOWNLOAD_EVENT, say);
    return () => window.removeEventListener(DOWNLOAD_EVENT, say);
  }, []);
}
