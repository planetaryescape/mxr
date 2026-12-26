import { useEffect } from "react";
import { toast } from "sonner";

export const ATTACHMENT_TOAST_ID = "attachment";
export const DOWNLOAD_FAILED_EVENT = "mxr:download-failed";

export function useFailedDownloads(): void {
  useEffect(() => {
    const say = (event: Event) => {
      if (!(event instanceof CustomEvent)) return;
      toast.error("Download failed", {
        id: ATTACHMENT_TOAST_ID,
        description: `${String(event.detail)} isn't in Downloads. Check that the folder has room, then try again.`,
      });
    };
    window.addEventListener(DOWNLOAD_FAILED_EVENT, say);
    return () => window.removeEventListener(DOWNLOAD_FAILED_EVENT, say);
  }, []);
}
