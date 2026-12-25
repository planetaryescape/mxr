import { X } from "lucide-react";
import { useState, type FormEvent } from "react";
import { toast } from "sonner";

import {
  SelectSetting,
  SettingItem,
  SettingItems,
  SettingRow,
  ToggleSetting,
} from "./settingsParts";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { useUiPrefs, type NotifyAbout } from "@/state/uiPrefsStore";

const ABOUT: { value: NotifyAbout; label: string }[] = [
  { value: "people-and-todos", label: "People and to-dos" },
  { value: "vips", label: "VIPs only" },
  { value: "everything", label: "All new mail" },
];

const ABOUT_HELP = {
  "people-and-todos":
    "Mail from a person, mail that became a to-do, and your VIPs. Notices and newsletters stay quiet.",
  vips: "Only the people in the list below.",
  everything: "Every email, notices and newsletters too.",
} satisfies Record<NotifyAbout, string>;

export function NotificationsSection() {
  const notificationsEnabled = useUiPrefs((state) => state.notificationsEnabled);
  const notifyAbout = useUiPrefs((state) => state.notifyAbout);
  const vipAllowlist = useUiPrefs((state) => state.vipAllowlist);
  const setNotificationsEnabled = useUiPrefs((state) => state.setNotificationsEnabled);
  const setNotifyAbout = useUiPrefs((state) => state.setNotifyAbout);
  const addVip = useUiPrefs((state) => state.addVip);
  const removeVip = useUiPrefs((state) => state.removeVip);
  const [vip, setVip] = useState("");

  const enable = async (checked: boolean) => {
    if (checked && typeof Notification !== "undefined") {
      const permission =
        Notification.permission === "default"
          ? await Notification.requestPermission()
          : Notification.permission;
      if (permission === "denied") {
        toast.error("Notifications are blocked", {
          description: "Allow notifications for this site in the browser, then try again.",
        });
        return;
      }
    }
    setNotificationsEnabled(checked);
  };

  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (!vip.trim()) return;
    addVip(vip.trim());
    setVip("");
  };

  return (
    <div>
      <ToggleSetting
        id="notifications-enabled"
        label="Notify me about new mail"
        description="Keep mxr open to get notifications."
        checked={notificationsEnabled}
        onChange={(checked) => void enable(checked)}
      />
      <SelectSetting
        label="Notify me about"
        description={ABOUT_HELP[notifyAbout]}
        value={notifyAbout}
        options={ABOUT}
        onChange={setNotifyAbout}
      />
      <SettingRow
        label="VIPs"
        description="People whose mail should always reach you. Add an address, or a whole company with @acme.com."
      >
        <form onSubmit={submit} className="flex gap-2">
          <Input
            aria-label="Add a VIP address or domain"
            value={vip}
            onChange={(event) => setVip(event.target.value)}
            placeholder="alice@example.com"
            type="text"
            inputMode="email"
            autoCapitalize="none"
            className="h-8 min-w-0 text-sm sm:w-56"
          />
          <Button type="submit" size="sm" variant="outline" disabled={!vip.trim()}>
            Add
          </Button>
        </form>
      </SettingRow>
      {vipAllowlist.length > 0 ? (
        <SettingItems label="VIPs">
          {vipAllowlist.map((item) => (
            <SettingItem
              key={item}
              title={item}
              actions={
                <Button
                  variant="ghost"
                  size="icon-sm"
                  aria-label={`Remove VIP ${item}`}
                  onClick={() => removeVip(item)}
                >
                  <X />
                </Button>
              }
            />
          ))}
        </SettingItems>
      ) : null}
    </div>
  );
}
