import { keyInit, pressAgain } from "./earlyKeys";

export const HOLD_REPLY_MS = 5000;
const CHECK_MS = 16;

export interface OpeningEmail {
  holds: (token: string) => boolean;
  ready: () => boolean;
  onGiveUp: (key: string) => void;
}

export interface HeldReply {
  isHolding: () => boolean;
  isReplaying: () => "first" | "after" | null;
  hold: (event: KeyboardEvent) => void;
  drop: () => void;
}

export function holdReply({ ready, onGiveUp }: OpeningEmail): HeldReply {
  let held: KeyboardEventInit[] = [];
  let since = 0;
  let timer: ReturnType<typeof setInterval> | undefined;
  let replaying: "first" | "after" | null = null;

  const drop = () => {
    clearInterval(timer);
    held = [];
  };

  const replay = () => {
    clearInterval(timer);
    replaying = "first";
    try {
      while (held.length > 0) {
        const [next, ...rest] = held;
        held = rest;
        if (next) pressAgain(next);
        replaying = "after";
      }
    } finally {
      replaying = null;
    }
  };

  const check = () => {
    if (ready()) replay();
    else if (Date.now() - since > HOLD_REPLY_MS) {
      const key = held[0]?.key ?? "";
      drop();
      onGiveUp(key);
    }
  };

  const hold = (event: KeyboardEvent) => {
    event.preventDefault();
    if (event.repeat) return;
    held = [...held, keyInit(event)];
    if (held.length > 1) return;
    since = Date.now();
    timer = setInterval(check, CHECK_MS);
  };

  return {
    hold,
    drop,
    isHolding: () => replaying === null && held.length > 0,
    isReplaying: () => replaying,
  };
}
