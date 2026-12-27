import { create } from "zustand";

import { isDaemonDown, probeDaemon } from "@/lib/daemonAvailability";
import { getBridgeBaseUrl } from "@/lib/tokenStorage";
import { useConnectionStore } from "@/state/connectionStore";

import { desktopApp } from "./desktopApp";

const RETURN_WAIT_MS = 15_000;

interface StartProblem {
  text: string;
  action: string;
}

const tryAgain = (text: string): StartProblem => ({ text, action: "Try again" });

const FAILED = tryAgain("It didn't start, so try again, or quit mxr and open it again.");
const SLOW = tryAgain("It is slow to start, so wait a minute, then try again.");
const PROBLEMS = new Map<string, StartProblem>([
  ["missing", tryAgain("Part of mxr is missing, so install the latest Mac app from mxr.sh.")],
  ["timeout", SLOW],
  [
    "another-computer",
    tryAgain("mxr is set to use another computer, so quit mxr and open it again to go there."),
  ],
  [
    "unsaved",
    {
      text: "It started at a new address and can't save your last edits there, so copy them before you leave this page.",
      action: "Leave and open mxr",
    },
  ],
]);

interface StartState {
  starting: boolean;
  problem: StartProblem | null;
}

const useStart = create<StartState>(() => ({ starting: false, problem: null }));

useConnectionStore.subscribe((state, previous) => {
  if (previous.daemonDown && !state.daemonDown) useStart.setState({ problem: null });
});

function starter() {
  const start = desktopApp()?.startMxr;
  const target = getBridgeBaseUrl();
  return start && target === window.location.origin && target.startsWith("http:") ? start : null;
}

function backWithin(ms: number): Promise<boolean> {
  if (!isDaemonDown()) return Promise.resolve(true);
  return new Promise((resolve) => {
    const finish = (back: boolean) => {
      clearTimeout(timer);
      off();
      resolve(back);
    };
    const timer = setTimeout(() => finish(false), ms);
    const off = useConnectionStore.subscribe((state) => {
      if (!state.daemonDown) finish(true);
    });
  });
}

async function startMxr(onStarted?: () => void): Promise<void> {
  const start = starter();
  if (!start || useStart.getState().starting) return;
  useStart.setState({ starting: true, problem: null });
  const { problem } = await start();
  if (problem) {
    useStart.setState({ starting: false, problem: PROBLEMS.get(problem) ?? FAILED });
    return;
  }
  await probeDaemon();
  const back = await backWithin(RETURN_WAIT_MS);
  useStart.setState({ starting: false, problem: back ? null : SLOW });
  if (back) onStarted?.();
}

export interface StartControl extends StartState {
  start: (onStarted?: () => void) => void;
}

export function useStartMxr(): StartControl | null {
  const state = useStart();
  return starter() ? { ...state, start: (onStarted) => void startMxr(onStarted) } : null;
}
