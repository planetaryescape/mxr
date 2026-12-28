/* @vitest-environment jsdom */

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, test, vi } from "vitest";

import { AccountIdentitiesContext, identitiesFrom } from "@/features/accounts/useAccountIdentities";

import type { RuntimeAccount } from "./api";
import { ComposeActionBar } from "./ComposeActionBar";
import { ComposeTopBar } from "./ComposeTopBar";

function setPlatform(platform: string) {
  Object.defineProperty(window.navigator, "platform", {
    value: platform,
    configurable: true,
  });
  Object.defineProperty(window.navigator, "userAgentData", {
    value: undefined,
    configurable: true,
  });
}

const account = {
  account_id: "acc-1",
  email: "alex@example.com",
  name: "Alex",
  enabled: true,
  is_default: true,
  provider_kind: "fake",
  editable: "full",
  source: "config",
} as unknown as RuntimeAccount;

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe("compose shortcut labels by platform", () => {
  test.each([
    [
      "macOS",
      "MacIntel",
      {
        send: "⌘↵",
        sendLater: "⇧⌘L",
        sendAndArchive: "⇧⌘↵",
        reload: "⇧⌘R",
        serverSave: "⇧⌘S",
      },
    ],
    [
      "Linux",
      "Linux x86_64",
      {
        send: "Ctrl+Enter",
        sendLater: "Ctrl+Shift+L",
        sendAndArchive: "Ctrl+Shift+Enter",
        reload: "Ctrl+Shift+R",
        serverSave: "Ctrl+Shift+S",
      },
    ],
  ])(
    "shows %s shortcut labels in ComposeActionBar and ComposeTopBar",
    async (_name, platform, expected) => {
      setPlatform(platform);
      const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
      const identities = identitiesFrom([account], false);

      render(
        <QueryClientProvider client={client}>
          <AccountIdentitiesContext.Provider value={identities}>
            <ComposeTopBar
              title="New message"
              busy={false}
              canServerSave
              onRefresh={() => undefined}
              onServerSave={() => undefined}
              onDiscard={() => undefined}
              accounts={[account]}
              accountId="acc-1"
              onAccountChange={() => undefined}
              addresses={["alex@example.com"]}
              fromAddress="alex@example.com"
              onFromChange={() => undefined}
            />
            <ComposeActionBar
              onSend={() => undefined}
              onSendLater={() => undefined}
              onSendAndArchive={() => undefined}
              onSendAndRemind={() => undefined}
              onSendAndRemindCustom={() => undefined}
              onAttach={() => undefined}
              uploading={0}
              busy={false}
              saveStatus=""
              dirty={false}
              saveError={null}
              onRetrySave={() => undefined}
              editorPreference="markdown"
              onEditorChange={() => undefined}
              onReturnToLetter={() => undefined}
              onOpenSnippets={() => undefined}
              onOpenSignatures={() => undefined}
            />
          </AccountIdentitiesContext.Provider>
        </QueryClientProvider>,
      );

      expect(screen.getByText(expected.send)).toBeVisible();

      fireEvent.pointerDown(screen.getByRole("button", { name: "More send options" }));
      expect(await screen.findByText(expected.sendLater)).toBeVisible();
      expect(screen.getByText(expected.sendAndArchive)).toBeVisible();

      fireEvent.keyDown(document.activeElement ?? document.body, { key: "Escape" });
      fireEvent.pointerDown(screen.getByRole("button", { name: "More compose actions" }));
      expect(await screen.findByText(expected.reload)).toBeVisible();
      expect(screen.getByText(expected.serverSave)).toBeVisible();
    },
  );
});
