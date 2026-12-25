import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Play } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { toast } from "sonner";

import { SettingRow, ToggleSetting } from "./settingsParts";
import { PageError, PageSkeleton } from "@/components/PageParts";
import { Button } from "@/components/ui/button";
import {
  chimeSettingsQuery,
  saveChimeSettings,
  type ChimeSettings,
  type ChimeSoundName,
  type ChimesPatch,
} from "@/features/sound/api";
import { previewSound } from "@/features/sound/player";
import type { Voice } from "@/features/sound/voices";
import { refuseWhileDaemonDown } from "@/lib/daemonAvailability";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";

const EVENTS = [
  { key: "sent", label: "After sending" },
  { key: "archived", label: "After finishing or archiving" },
  { key: "snoozed", label: "After snoozing" },
] as const satisfies readonly { key: keyof ChimeSettings; label: string }[];

const SOUND_OPTIONS: { value: ChimeSoundName; label: string }[] = [
  { value: "sent", label: "Sent" },
  { value: "archive", label: "Archive" },
  { value: "pop", label: "Pop" },
  { value: "glass", label: "Glass" },
  { value: "bell", label: "Bell" },
  { value: "thud", label: "Thud" },
  { value: "alert", label: "Alert" },
  { value: "none", label: "None" },
];

const VOLUME_SAVE_DELAY_MS = 300;

export function SoundSection() {
  const queryClient = useQueryClient();
  const settings = useQuery(chimeSettingsQuery);
  const latestChange = useRef(0);
  const save = useMutation({
    mutationFn: ({ patch }: { patch: ChimesPatch; change: number; before?: ChimeSettings }) =>
      saveChimeSettings(patch),
    scope: { id: "notification-chimes" },
    onSuccess: (saved, { change }) => {
      if (change === latestChange.current) {
        queryClient.setQueryData(chimeSettingsQuery.queryKey, saved);
      }
    },
    onError: (error, { change, before }) => {
      toast.error("Couldn't save the sound setting", { description: error.message });
      if (change === latestChange.current) {
        if (before) queryClient.setQueryData(chimeSettingsQuery.queryKey, before);
        void queryClient.invalidateQueries({ queryKey: chimeSettingsQuery.queryKey });
      }
    },
  });
  const update = (patch: ChimesPatch) => {
    if (refuseWhileDaemonDown("change the sound setting")) return;
    latestChange.current += 1;
    const before = queryClient.getQueryData<ChimeSettings>(chimeSettingsQuery.queryKey);
    queryClient.setQueryData<ChimeSettings>(chimeSettingsQuery.queryKey, (current) =>
      current ? { ...current, ...definedFields(patch) } : current,
    );
    save.mutate({ patch, change: latestChange.current, before });
  };

  const config = settings.data;
  const [volume, setVolume] = useState<number | null>(null);
  const volumeTimer = useRef<ReturnType<typeof setTimeout> | null>(null);
  useEffect(
    () => () => {
      if (volumeTimer.current) clearTimeout(volumeTimer.current);
    },
    [],
  );

  if (settings.isLoading) {
    return <PageSkeleton rows={3} label="Loading the sound setting" />;
  }
  if (!config) {
    return (
      <PageError
        title="Couldn't load your sound settings"
        error={settings.error}
        onRetry={() => void settings.refetch()}
      />
    );
  }

  const shownVolume = volume ?? config.volume;
  const onVolume = (next: number) => {
    setVolume(next);
    if (volumeTimer.current) clearTimeout(volumeTimer.current);
    volumeTimer.current = setTimeout(() => {
      update({ volume: next });
      setVolume(null);
    }, VOLUME_SAVE_DELAY_MS);
  };
  const preview = (voice: Voice) => previewSound(voice, shownVolume);

  return (
    <div>
      <ToggleSetting
        id="sound-enabled"
        label="Play a soft sound when I finish something"
        description="When you finish a to-do, send, archive or snooze, and when nothing is left. Silent while mxr is in the background."
        checked={config.enabled}
        onChange={(enabled) => {
          update({ enabled });
          if (enabled) preview("low_tide");
        }}
      />
      <SettingRow
        label="Volume"
        htmlFor="sound-volume"
        description={`${Math.round(shownVolume * 100)}%`}
      >
        <input
          id="sound-volume"
          type="range"
          min={0}
          max={1}
          step={0.05}
          value={shownVolume}
          onChange={(event) => onVolume(Number(event.target.value))}
          className="w-48 accent-primary"
        />
      </SettingRow>
      {EVENTS.map((event) => {
        const sound = config[event.key];
        return (
          <SettingRow key={event.key} label={event.label}>
            <div className="flex items-center gap-2">
              <Select
                value={sound}
                onValueChange={(next) => update(soundPatch(event.key, next as ChimeSoundName))}
              >
                <SelectTrigger className="h-8 w-36 text-sm" aria-label={event.label}>
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  {SOUND_OPTIONS.map((option) => (
                    <SelectItem key={option.value} value={option.value} className="text-sm">
                      {option.label}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
              <Button
                variant="ghost"
                size="icon-sm"
                aria-label={`Hear the sound ${event.label.toLowerCase()}`}
                disabled={sound === "none"}
                onClick={() => sound !== "none" && preview(sound)}
              >
                <Play />
              </Button>
            </div>
          </SettingRow>
        );
      })}
      <SettingRow label="When nothing is left" description="Two soft notes.">
        <Button
          variant="ghost"
          size="icon-sm"
          aria-label="Hear the sound when nothing is left"
          onClick={() => preview("low_tide")}
        >
          <Play />
        </Button>
      </SettingRow>
    </div>
  );
}

function definedFields(patch: ChimesPatch): Partial<ChimeSettings> {
  return Object.fromEntries(
    Object.entries(patch).filter(([, value]) => value !== undefined && value !== null),
  ) as Partial<ChimeSettings>;
}

function soundPatch(key: (typeof EVENTS)[number]["key"], sound: ChimeSoundName): ChimesPatch {
  const patch: ChimesPatch = {};
  patch[key] = sound;
  return patch;
}
