import { X } from "lucide-react";
import { useState, type FormEvent } from "react";
import { toast } from "sonner";

import { SettingItem, SettingItems, SettingRow, ToggleSetting } from "./settingsParts";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { useUiPrefs } from "@/state/uiPrefsStore";

export function NotificationsSection() {
  const notificationsEnabled = useUiPrefs((state) => state.notificationsEnabled);
  const notifyAllNewMail = useUiPrefs((state) => state.notifyAllNewMail);
  const vipAllowlist = useUiPrefs((state) => state.vipAllowlist);
  const setNotificationsEnabled = useUiPrefs((state) => state.setNotificationsEnabled);
  const setNotifyAllNewMail = useUiPrefs((state) => state.setNotifyAllNewMail);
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
        description="Shows a notification when one of your VIPs writes. Keep mxr open to get them."
        checked={notificationsEnabled}
        onChange={(checked) => void enable(checked)}
      />
      <ToggleSetting
        id="notifications-all"
        label="Notify for all new mail"
        description="Everyone, not only your VIPs."
        checked={notifyAllNewMail}
        onChange={setNotifyAllNewMail}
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
