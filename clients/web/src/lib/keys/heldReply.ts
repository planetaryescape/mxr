import { keyInit, pressAgain } from "./earlyKeys";

export const HOLD_REPLY_MS = 5000;
const CHECK_MS = 16;

export type Arrival = "coming" | "here" | "another";

export interface OpeningEmail {
  holds: (token: string) => boolean;
  email: () => string | null;
  arrival: (email: string | null) => Arrival;
  onGiveUp: (key: string) => void;
  onAnother: (key: string) => void;
}

export interface HeldReply {
  isHolding: () => boolean;
  isReplaying: () => "first" | "after" | null;
  hold: (event: KeyboardEvent) => void;
  drop: () => void;
}

export function holdReply({ email, arrival, onGiveUp, onAnother }: OpeningEmail): HeldReply {
  let held: KeyboardEventInit[] = [];
  let since = 0;
  let awaited: string | null = null;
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
    const state = arrival(awaited);
    if (state === "here") {
      replay();
      return;
    }
    const late = Date.now() - since > HOLD_REPLY_MS;
    if (state === "coming" && !late) return;
    const key = held[0]?.key ?? "";
    drop();
    if (state === "another") onAnother(key);
    else onGiveUp(key);
  };

  const hold = (event: KeyboardEvent) => {
    event.preventDefault();
    if (event.repeat) return;
    held = [...held, keyInit(event)];
    if (held.length > 1) return;
    since = Date.now();
    awaited = email();
    timer = setInterval(check, CHECK_MS);
  };

  return {
    hold,
    drop,
    isHolding: () => replaying === null && held.length > 0,
    isReplaying: () => replaying,
  };
}
