import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { toast } from "sonner";

import { Button } from "@/components/ui/button";
import { refuseWhileDaemonDown } from "@/lib/daemonAvailability";

import { chimeSettingsQuery, saveChimeSettings } from "./api";
import { previewSound } from "./player";

const ANSWERED = "mxr.soundOffer.answered";

export function SoundOffer() {
  const queryClient = useQueryClient();
  const { data: settings } = useQuery(chimeSettingsQuery);
  const [answered, setAnswered] = useState(wasAnswered);
  if (!settings || settings.enabled || answered) return null;
  const answer = () => {
    rememberAnswer();
    setAnswered(true);
  };
  const turnOn = async () => {
    if (refuseWhileDaemonDown("change the sound setting")) return;
    previewSound("low_tide", settings.volume);
    try {
      const saved = await saveChimeSettings({ enabled: true });
      queryClient.setQueryData(chimeSettingsQuery.queryKey, saved);
      answer();
      toast.success("Sound is on", { description: "Change it in Settings, under Sound." });
    } catch (error) {
      toast.error("Couldn't turn the sound on", {
        description: error instanceof Error ? error.message : String(error),
      });
    }
  };
  return (
    <div
      role="group"
      aria-label="Sound"
      className="type-body mt-3 flex flex-wrap items-center gap-x-3 gap-y-1 text-text-2"
    >
      <span>Hear a soft sound when you finish something?</span>
      <span className="flex gap-1">
        <Button size="sm" variant="outline" onClick={() => void turnOn()}>
          Turn on
        </Button>
        <Button size="sm" variant="ghost" onClick={answer}>
          No thanks
        </Button>
      </span>
    </div>
  );
}

function wasAnswered(): boolean {
  try {
    return window.localStorage.getItem(ANSWERED) === "true";
  } catch {
    return true;
  }
}

function rememberAnswer(): void {
  try {
    window.localStorage.setItem(ANSWERED, "true");
  } catch {
    return;
  }
}
