const CHANNEL = "mxr.sends";

export interface SendNews {
  stoppedDraftId?: string;
}

function openChannel(): BroadcastChannel | null {
  return typeof BroadcastChannel === "undefined" ? null : new BroadcastChannel(CHANNEL);
}

export function tellOtherWindows(news: SendNews): void {
  const channel = openChannel();
  // eslint-disable-next-line unicorn/require-post-message-target-origin -- a BroadcastChannel has no target origin
  channel?.postMessage(news);
  channel?.close();
}

export function hearOtherWindows(listener: (news: SendNews) => void): () => void {
  const channel = openChannel();
  channel?.addEventListener("message", (event: MessageEvent<SendNews>) => listener(event.data));
  return () => channel?.close();
}
