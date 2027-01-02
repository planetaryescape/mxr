import { Eye, EyeOff } from "lucide-react";
import { createMxrClient, isBridgeRequestError, isBridgeUnauthorizedError } from "mxr-sdk";
import { useState } from "react";

import { RemoteAccessSection } from "./RemoteAccessSection";
import { SettingGroup, SettingNote } from "./settingsParts";
import { Details } from "@/components/Details";
import { Alert } from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { useBridgeToken } from "@/hooks/useBridgeToken";
import { copyCommand, KEY_COMMAND } from "@/lib/copyCommand";
import { getBridgeBaseUrl, getToken } from "@/lib/tokenStorage";
import { assertTarget } from "@/lib/workspaceOwner";

const REJECTED = "mxr did not accept the access key. Paste a current one to reconnect.";
const MISSING = "This browser has no access key yet.";

export function TokenSection() {
  const { token, setToken, clearToken, hasToken } = useBridgeToken();
  const [draft, setDraft] = useState(token);
  const [reveal, setReveal] = useState(false);
  const reason = new URLSearchParams(window.location.search).get("reason");
  const [error, setError] = useState<string | null>(() => {
    if (reason !== "expired") return null;
    return hasToken ? REJECTED : MISSING;
  });
  const [checking, setChecking] = useState(false);

  if (token === "browser-session") {
    if (reason === "expired") {
      return (
        <div className="space-y-4">
          <Alert variant="destructive">You were signed out, or your access was removed.</Alert>
          <Button onClick={() => window.location.assign("/")}>Sign in again</Button>
        </div>
      );
    }
    return <RemoteAccessSection />;
  }

  return (
    <form
      action="/now"
      method="get"
      aria-busy={checking}
      onSubmit={async (event) => {
        event.preventDefault();
        if (checking || !draft.trim()) return;
        const form = event.currentTarget;
        const candidate = draft.trim();
        const target = getBridgeBaseUrl();
        setChecking(true);
        setError(null);
        let saving = false;
        try {
          const bridge = createMxrClient({
            baseUrl: target,
            token: candidate,
            autoLocalToken: false,
            retry: { maxRetries: 0 },
          });
          await bridge.get("/api/v1/admin/status");
          assertTarget(target);
          saving = true;
          setToken(candidate);
          if (getToken() !== candidate) throw new Error("Browser storage unavailable");
          form.submit();
        } catch (failure) {
          if (isBridgeUnauthorizedError(failure)) {
            setError(REJECTED);
            return;
          }
          if (isBridgeRequestError(failure)) {
            setError(`mxr answered with an error (${failure.status}). Try again.`);
            return;
          }
          setError(
            saving
              ? "This browser would not save the key. Allow site data for mxr, then try again."
              : "Couldn't reach mxr. Check that it is running, then try again.",
          );
        } finally {
          setChecking(false);
        }
      }}
    >
      <SettingNote className="mb-5">
        On the computer that runs mxr, this usually happens by itself. You only need a key if this
        page asks for one.
      </SettingNote>
      {error ? (
        <Alert variant="destructive" className="type-body mb-4 px-3 py-2">
          {error}
        </Alert>
      ) : null}
      <SettingGroup label="Access key">
        <div className="grid gap-4 py-3">
          <div className="space-y-1.5">
            <p className="type-body text-text-2">
              Run this in a terminal on the computer that runs mxr. It prints your key.
            </p>
            <div className="flex flex-wrap items-center gap-2">
              <code className="font-mono text-sm text-text-1">{KEY_COMMAND}</code>
              <Button
                variant="outline"
                size="sm"
                type="button"
                onClick={() => copyCommand(KEY_COMMAND)}
              >
                Copy command
              </Button>
            </div>
          </div>
          <div className="space-y-1.5">
            <Label htmlFor="token-input" className="sr-only">
              Access key
            </Label>
            <div className="flex gap-2">
              <Input
                id="token-input"
                type={reveal ? "text" : "password"}
                value={draft}
                onChange={(e) => setDraft(e.target.value)}
                placeholder="Paste your key"
                className="h-9 font-mono text-sm"
                autoComplete="off"
                autoCapitalize="none"
                autoCorrect="off"
                spellCheck={false}
                disabled={checking}
              />
              <Button
                variant="outline"
                size="icon"
                type="button"
                onClick={() => setReveal((r) => !r)}
                aria-label={reveal ? "Hide key" : "Show key"}
              >
                {reveal ? <EyeOff className="size-4" /> : <Eye className="size-4" />}
              </Button>
            </div>
          </div>
          <div className="flex flex-wrap gap-2">
            <Button type="submit" size="sm" disabled={!draft.trim() || checking}>
              {checking ? "Connecting…" : "Save and connect"}
            </Button>
            <Button
              variant="outline"
              size="sm"
              type="button"
              disabled={!hasToken || checking}
              onClick={() => {
                clearToken();
                window.location.reload();
              }}
            >
              Forget this key
            </Button>
          </div>
        </div>
      </SettingGroup>
      <Details className="mt-4">
        <p className="type-meta max-w-[65ch] text-text-2">
          The key is the bridge token of the mxr daemon. It is in the <code>bridge-token</code> file
          of the active profile, which only your user account can read. This browser keeps a copy in
          its local storage. On the same computer, the browser asks the daemon for it.
        </p>
      </Details>
    </form>
  );
}
