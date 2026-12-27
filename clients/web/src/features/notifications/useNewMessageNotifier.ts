import { useNavigate } from "@tanstack/react-router";
import { useCallback } from "react";

import type { DaemonEvent } from "@/api/events";
import { useDaemonEvents } from "@/hooks/useDaemonEvents";
import { useUiPrefs } from "@/state/uiPrefsStore";

import { mailAlert } from "./mailAlert";

export function useNewMessageNotifier(): void {
  const navigate = useNavigate();
  const enabled = useUiPrefs((state) => state.notificationsEnabled);
  const about = useUiPrefs((state) => state.notifyAbout);
  const vips = useUiPrefs((state) => state.vipAllowlist);

  useDaemonEvents(
    useCallback(
      (event: DaemonEvent) => {
        if (!enabled || !("Notification" in window) || Notification.permission !== "granted") {
          return;
        }
        const alert = mailAlert(event, { about, vips });
        if (!alert) return;
        const { threadId } = alert;
        const notification = new Notification(alert.title, { body: alert.body, tag: alert.tag });
        notification.addEventListener(
          "click",
          () => {
            window.focus();
            void (threadId
              ? navigate({
                  to: "/m/$mailbox/$threadId",
                  params: { mailbox: "inbox", threadId },
                })
              : navigate({ to: "/m/$mailbox", params: { mailbox: "inbox" } }));
          },
          { once: true },
        );
      },
      [about, enabled, navigate, vips],
    ),
  );
}
