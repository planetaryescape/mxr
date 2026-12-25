import type { DaemonEvent } from "mxr-sdk";

import type { ConnectionStatus } from "@/lib/ws";

export type ShareMessage =
  | { kind: "hello" }
  | { kind: "reconnect"; forgetCursor?: boolean }
  | { kind: "status"; status: ConnectionStatus; cursor?: string }
  | { kind: "cursor"; cursor?: string }
  | { kind: "event"; event: DaemonEvent }
  | { kind: "heartbeat" };

interface ShareHandlers {
  onLead: () => void;
  onFollow: () => void;
  onMessage: (message: ShareMessage) => void;
}

const ANSWER_WAIT_MS = 4_000;

export class EventShare {
  private readonly channel: BroadcastChannel;
  private readonly abort = new AbortController();
  private holding: AbortController | undefined;
  private answerTimer: ReturnType<typeof setTimeout> | undefined;

  static supported(): boolean {
    return (
      typeof navigator !== "undefined" &&
      navigator.locks !== undefined &&
      typeof BroadcastChannel !== "undefined"
    );
  }

  constructor(
    private readonly name: string,
    private readonly handlers: ShareHandlers,
  ) {
    this.channel = new BroadcastChannel(name);
    this.channel.addEventListener("message", ({ data }: MessageEvent<ShareMessage>) => {
      if (data.kind !== "hello" && data.kind !== "reconnect") this.stopWaiting();
      this.handlers.onMessage(data);
    });
    this.waitForTurn();
    this.post({ kind: "hello" });
  }

  get leading(): boolean {
    return this.holding !== undefined;
  }

  post(message: ShareMessage): void {
    // oxlint-disable-next-line unicorn/require-post-message-target-origin
    this.channel.postMessage(message);
  }

  checkLeader(message: ShareMessage = { kind: "hello" }): void {
    if (this.leading) return;
    this.post(message);
    this.answerTimer ??= setTimeout(() => {
      this.answerTimer = undefined;
      if (!this.leading && !this.abort.signal.aborted) this.takeOver();
    }, ANSWER_WAIT_MS);
  }

  close(): void {
    this.stopWaiting();
    this.abort.abort();
    this.holding?.abort();
    this.holding = undefined;
    this.channel.close();
  }

  private startLeading(): AbortController {
    const holding = new AbortController();
    this.holding = holding;
    this.stopWaiting();
    this.handlers.onLead();
    return holding;
  }

  private stopWaiting(): void {
    clearTimeout(this.answerTimer);
    this.answerTimer = undefined;
  }

  private waitForTurn(): void {
    void this.lead({ signal: this.abort.signal });
  }

  private takeOver(): void {
    void this.lead({ steal: true });
  }

  private async lead(options: LockOptions): Promise<void> {
    try {
      await navigator.locks.request(this.name, options, async () => {
        if (this.abort.signal.aborted || this.leading) return;
        const holding = this.startLeading();
        await new Promise<void>((resolve) => {
          holding.signal.addEventListener("abort", () => resolve(), { once: true });
        });
      });
    } catch {
      if (this.abort.signal.aborted) return;
      if (!this.leading) {
        this.startLeading();
        return;
      }
      this.holding = undefined;
      this.handlers.onFollow();
      this.waitForTurn();
    }
  }
}
