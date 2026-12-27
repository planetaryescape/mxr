import { useCallback, useEffect, useRef } from "react";

const CHANNEL = "mxr.openDrafts";

interface OpenDraftMessage {
  draftId: string;
  editor: string;
  kind: "open" | "here" | "closed";
}

export function useOpenElsewhere(draftId: string | undefined): () => boolean {
  const others = useRef(new Set<string>());

  useEffect(() => {
    if (!draftId || typeof BroadcastChannel === "undefined") return;
    const known = new Set<string>();
    others.current = known;
    const editor = crypto.randomUUID();
    const channel = new BroadcastChannel(CHANNEL);
    const say = (kind: OpenDraftMessage["kind"]) => {
      const message: OpenDraftMessage = { draftId, editor, kind };
      // eslint-disable-next-line unicorn/require-post-message-target-origin -- a BroadcastChannel has no target origin
      channel.postMessage(message);
    };
    channel.addEventListener("message", ({ data }: MessageEvent<OpenDraftMessage>) => {
      if (data.draftId !== draftId) return;
      if (data.kind === "closed") known.delete(data.editor);
      else known.add(data.editor);
      if (data.kind === "open") say("here");
    });
    const leave = (event: PageTransitionEvent) => {
      if (!event.persisted) say("closed");
    };
    window.addEventListener("pagehide", leave);
    say("open");
    return () => {
      window.removeEventListener("pagehide", leave);
      say("closed");
      channel.close();
    };
  }, [draftId]);

  return useCallback(() => others.current.size > 0, []);
}
