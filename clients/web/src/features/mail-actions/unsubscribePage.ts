import { toast } from "sonner";

export const OPEN_PAGE_STATUS = "open_page";

export function openUnsubscribePage(url: string): void {
  window.open(url, "_blank", "noopener,noreferrer");
}

export function openPreviewedPage(
  preview: { open_url?: string | null } | null | undefined,
): string | undefined {
  const url = preview?.open_url;
  if (!url) return undefined;
  openUnsubscribePage(url);
  return url;
}

export function pageToFinish(outcome: {
  status: string;
  open_url?: string | null;
}): string | null | undefined {
  return outcome.status === OPEN_PAGE_STATUS ? outcome.open_url : null;
}

export function archivedMessage(
  archived: string,
  page: string | null | undefined,
  opened: string | undefined,
  noMethod: boolean,
): string {
  if (noMethod) return `Archived ${archived}`;
  if (!page) return `Unsubscribed and archived ${archived}`;
  return page === opened
    ? `Opened the unsubscribe page and archived ${archived}`
    : `Archived ${archived}`;
}

export function announceUnsubscribePage(name: string, page: string, opened: string | undefined) {
  if (page === opened) {
    toast.success(`Opened the unsubscribe page for ${name}. Finish there.`);
    return;
  }
  toast.info(`Open the unsubscribe page for ${name} to finish.`, {
    action: { label: "Open page", onClick: () => openUnsubscribePage(page) },
  });
}

export function announceUnsubscribed(name: string, page: string | null | undefined) {
  if (page) announceUnsubscribePage(name, page, undefined);
  else toast.success(`Unsubscribed from ${name}`);
}

export function remindUnopenedPage(
  name: string,
  page: string | null | undefined,
  opened: string | undefined,
) {
  if (page && page !== opened) announceUnsubscribePage(name, page, opened);
}
