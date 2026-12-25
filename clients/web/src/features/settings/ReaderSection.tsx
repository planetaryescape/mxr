import { X } from "lucide-react";

import {
  SelectSetting,
  SettingGroup,
  SettingItem,
  SettingItems,
  SettingRow,
} from "./settingsParts";
import { Button } from "@/components/ui/button";
import {
  readEmailHtmlSenderOverrides,
  useUiPrefs,
  type EmailHtmlTheme,
  type ReaderLayout,
  type ReaderView,
} from "@/state/uiPrefsStore";

export function ReaderSection() {
  const prefs = useUiPrefs();
  const emailHtmlSenderOverrides = readEmailHtmlSenderOverrides(prefs.emailHtmlSenderOverrides);
  return (
    <div>
      <SelectSetting<ReaderLayout>
        label="Layout"
        description="Keep the list beside a conversation, or give the conversation the whole page."
        value={prefs.readerLayout}
        options={[
          { value: "split", label: "List and conversation" },
          { value: "full", label: "Full page" },
        ]}
        onChange={prefs.setReaderLayout}
      />
      <SelectSetting<ReaderView>
        label="Open messages as"
        description="Reader view removes the design and keeps the words. Plain text shows only the text the sender included."
        value={prefs.readerView}
        options={[
          { value: "formatted", label: "As the sender designed" },
          { value: "reader", label: "Reader view" },
          { value: "plain", label: "Plain text" },
        ]}
        onChange={prefs.setReaderView}
      />
      <SelectSetting<"threads" | "messages">
        label="List shows"
        description="Group replies together, or list every message on its own."
        value={prefs.listMode}
        options={[
          { value: "threads", label: "Conversations" },
          { value: "messages", label: "Messages" },
        ]}
        onChange={prefs.setListMode}
      />
      <SelectSetting<EmailHtmlTheme>
        label="Designed mail in dark themes"
        description="Automatic darkens simple mail and leaves designed mail alone. You can also choose per message."
        value={prefs.emailHtmlTheme}
        options={[
          { value: "auto", label: "Automatic" },
          { value: "dark", label: "Always dark" },
          { value: "original", label: "Original colours" },
        ]}
        onChange={prefs.setEmailHtmlTheme}
      />
      {emailHtmlSenderOverrides.length > 0 ? (
        <SettingGroup
          label="Colours you chose for a sender"
          description="These win over the choice above."
        >
          <SettingItems label="Colours you chose for a sender">
            {emailHtmlSenderOverrides.map(({ sender, theme }) => (
              <SettingItem
                key={sender}
                title={sender}
                meta={theme === "dark" ? "Always dark" : "Original colours"}
                actions={
                  <Button
                    variant="ghost"
                    size="icon-sm"
                    aria-label={`Forget the colours for ${sender}`}
                    onClick={() => prefs.forgetEmailHtmlThemeForSender(sender)}
                  >
                    <X />
                  </Button>
                }
              />
            ))}
          </SettingItems>
        </SettingGroup>
      ) : null}
      <SettingRow
        label="Always load images from"
        description={
          prefs.remoteImageSenders.length === 0
            ? "Images stay blocked, because they tell senders you opened their mail. Senders you choose to trust appear here."
            : "Images from everyone else stay blocked until you ask for them."
        }
      />
      {prefs.remoteImageSenders.length > 0 ? (
        <SettingItems label="Senders whose images always load">
          {prefs.remoteImageSenders.map((sender) => (
            <SettingItem
              key={sender}
              title={sender}
              actions={
                <Button
                  variant="ghost"
                  size="icon-sm"
                  aria-label={`Stop loading images from ${sender}`}
                  onClick={() => prefs.forgetRemoteImagesFrom(sender)}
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
