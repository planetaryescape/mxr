import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useState, type KeyboardEvent } from "react";

import { KeyChip } from "@/components/KeyChip";
import { Button } from "@/components/ui/button";
import { SettingRow } from "@/features/settings/settingsParts";

import { desktopApp, keysFromEvent, type DesktopApp } from "./desktopApp";

export function NewMessageShortcutRow() {
  const app = desktopApp();
  return app ? <ShortcutChoice app={app} /> : null;
}

const shortcutKey = ["desktop-shortcut"] as const;

function ShortcutChoice({ app }: { app: DesktopApp }) {
  const qc = useQueryClient();
  const shortcut = useQuery({ queryKey: shortcutKey, queryFn: () => app.getShortcut() });
  const [listening, setListening] = useState(false);
  const current = shortcut.data;
  if (!current) return null;

  const change = async (keys: string | null) => {
    setListening(false);
    qc.setQueryData(shortcutKey, await app.setShortcut(keys));
  };
  const onKeyDown = (event: KeyboardEvent) => {
    if (!listening || event.key === "Tab") return;
    event.preventDefault();
    event.stopPropagation();
    if (event.key === "Escape") {
      setListening(false);
      return;
    }
    const keys = keysFromEvent(event.nativeEvent);
    if (keys) void change(keys);
  };
  const problem =
    current.error ??
    (current.active ? null : "This shortcut doesn't work now. Another app may use it.");

  return (
    <SettingRow
      label="New message from any app"
      description={
        problem ? (
          <span role="alert" className="text-danger">
            {problem}
          </span>
        ) : (
          "Brings mxr forward with an empty message. Works while mxr is running."
        )
      }
    >
      <div className="flex items-center gap-2">
        {listening ? null : (
          <KeyChip className="pointer-coarse:inline-flex">{current.label}</KeyChip>
        )}
        <Button
          size="sm"
          variant="secondary"
          data-keys-owner={listening ? "" : undefined}
          onClick={() => setListening(!listening)}
          onBlur={() => setListening(false)}
          onKeyDown={onKeyDown}
        >
          {listening ? "Press the new keys, or Esc" : "Change"}
        </Button>
        {current.isDefault || listening ? null : (
          <Button size="sm" variant="ghost" onClick={() => void change(null)}>
            Use the default
          </Button>
        )}
      </div>
    </SettingRow>
  );
}
