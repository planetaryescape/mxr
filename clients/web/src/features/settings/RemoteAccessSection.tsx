import { useQuery, useQueryClient } from "@tanstack/react-query";
import { Check, Copy, ExternalLink, KeyRound, LogOut, QrCode, RefreshCw } from "lucide-react";
import { useEffect, useRef, useState } from "react";

import {
  approveBrowserSignIn,
  approveDevicePairing,
  createQrSignInTicket,
  deletePasskey,
  fetchRemoteAccessOverview,
  isPasskeyRegistrationSupported,
  registerNewPasskey,
  rejectBrowserSignIn,
  rejectDevicePairing,
  renamePasskey,
  revokeDeviceClient,
  signOutBrowserSession,
  syncAcceptedPasskeys,
  type QrSignInTicket,
} from "./remoteAccessApi";
import {
  ConfirmDelete,
  SettingGroup,
  SettingItem,
  SettingItems,
  SettingNote,
} from "./settingsParts";
import { PageEmpty } from "@/components/PageParts";
import { Alert } from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { useBridgeToken } from "@/hooks/useBridgeToken";
import { formatDate } from "@/lib/format";

function formatEpoch(epoch: number | null): string {
  return epoch ? formatDate(new Date(epoch * 1000)) : "never";
}

function formatCapabilities(caps: string[]): string {
  const labels: Record<string, string> = {
    mail_read: "Read",
    mail_send: "Send",
    mail_triage: "Sort",
    mail_ai: "Summaries and drafts",
    remote_admin: "Manage devices",
  };
  return caps.map((c) => labels[c] ?? c).join(", ");
}

function checkCode(challenge: string): string {
  return (challenge.slice(0, 12).match(/.{1,4}/g) ?? []).join(" ");
}

export function RemoteAccessSection() {
  const { token } = useBridgeToken();
  const queryClient = useQueryClient();
  const isHostedBrowser = token === "browser-session";
  const [passkeySupported, setPasskeySupported] = useState(false);
  const [busyKey, setBusyKey] = useState<string | null>(null);
  const [notice, setNotice] = useState<{ kind: "ok" | "error"; text: string } | null>(null);
  const [renamingId, setRenamingId] = useState<string | null>(null);
  const [renameDraft, setRenameDraft] = useState("");
  const [qrTicket, setQrTicket] = useState<QrSignInTicket | null>(null);
  const [qrSecondsLeft, setQrSecondsLeft] = useState(0);

  const overviewQuery = useQuery({
    queryKey: ["remote-access-overview"],
    queryFn: fetchRemoteAccessOverview,
    enabled: isHostedBrowser,
    staleTime: 0,
    refetchInterval: 5_000,
  });

  const lastSyncedUpdatedAt = useRef<number>(overviewQuery.dataUpdatedAt);

  useEffect(() => {
    void isPasskeyRegistrationSupported().then(setPasskeySupported);
  }, []);

  useEffect(() => {
    const data = overviewQuery.data;
    if (
      !data ||
      overviewQuery.dataUpdatedAt === 0 ||
      overviewQuery.dataUpdatedAt <= lastSyncedUpdatedAt.current ||
      overviewQuery.fetchStatus !== "idle"
    ) {
      return;
    }
    lastSyncedUpdatedAt.current = overviewQuery.dataUpdatedAt;
    void syncAcceptedPasskeys(data.rp_id, data.user_id, data.passkeys);
  }, [overviewQuery.data, overviewQuery.dataUpdatedAt, overviewQuery.fetchStatus]);

  useEffect(() => {
    if (!qrTicket) {
      setQrSecondsLeft(0);
      return;
    }
    const tick = () => {
      const left = Math.max(0, Math.floor(qrTicket.expires_at - Date.now() / 1000));
      setQrSecondsLeft(left);
      if (left === 0) {
        setQrTicket(null);
      }
    };
    tick();
    const timer = window.setInterval(tick, 1000);
    return () => window.clearInterval(timer);
  }, [qrTicket]);

  if (!isHostedBrowser) {
    return (
      <PageEmpty
        title="Open mxr at its web address to manage devices"
        body="Passkeys, signing in on a phone and approving new devices appear here when you reach this mailbox from the internet. On this computer, mxr signs you in by itself."
        action={
          <Button size="sm" variant="outline" asChild>
            <a href="https://mxr.sh/guides/remote-mailbox/" target="_blank" rel="noreferrer">
              Set up a web address
              <ExternalLink aria-hidden className="size-3.5" />
            </a>
          </Button>
        }
      />
    );
  }

  async function refreshOverview() {
    await queryClient.invalidateQueries({ queryKey: ["remote-access-overview"] });
  }

  async function runAction(key: string, fn: () => Promise<void>, okMessage?: string) {
    setBusyKey(key);
    setNotice(null);
    try {
      await fn();
      await refreshOverview();
      if (okMessage) setNotice({ kind: "ok", text: okMessage });
    } catch (error) {
      const text = error instanceof Error ? error.message : "Action failed.";
      setNotice({ kind: "error", text });
    } finally {
      setBusyKey(null);
    }
  }

  const data = overviewQuery.data;
  const activeClients = (data?.clients ?? []).filter((c) => c.revoked_at === null);
  const pendingBrowsers = (data?.browser_approvals ?? []).filter((a) => !a.approved);
  const pendingPairings = (data?.device_pairings ?? []).filter((p) => !p.approved);

  const busy = busyKey !== null;

  return (
    <div>
      {notice ? (
        <Alert
          variant={notice.kind === "error" ? "destructive" : "default"}
          className="type-body mb-4"
        >
          {notice.text}
        </Alert>
      ) : null}

      {overviewQuery.isError ? (
        <Alert variant="destructive" className="type-body mb-4">
          {overviewQuery.error instanceof Error
            ? overviewQuery.error.message
            : "Couldn't load your devices."}
        </Alert>
      ) : null}

      <SettingGroup
        label="Passkeys"
        description="Sign in with your face, your fingerprint or a security key."
        actions={
          passkeySupported && data?.passkeys_supported !== false ? (
            <Button
              size="sm"
              disabled={busy}
              onClick={() =>
                void runAction(
                  "register-passkey",
                  async () => {
                    await registerNewPasskey();
                  },
                  "Passkey added. You can now sign in with one tap.",
                )
              }
            >
              <KeyRound className="size-3.5" />
              {busyKey === "register-passkey" ? "Waiting for your passkey…" : "Add a passkey"}
            </Button>
          ) : null
        }
      >
        {data && data.passkeys.length === 0 ? (
          <SettingNote className="py-3">
            Your passkeys appear here. With one, you never need a sign-in code again.
          </SettingNote>
        ) : null}
        {data && data.passkeys.length > 0 ? (
          <SettingItems label="Passkeys">
            {data.passkeys.map((passkey) => {
              if (renamingId === passkey.credential_id) {
                return (
                  <li key={passkey.credential_id} className="py-2.5">
                    <form
                      className="flex flex-wrap items-center gap-2"
                      onSubmit={(event) => {
                        event.preventDefault();
                        if (!renameDraft.trim()) return;
                        void runAction(
                          `rename:${passkey.credential_id}`,
                          async () => {
                            await renamePasskey(passkey.credential_id, renameDraft.trim());
                            setRenamingId(null);
                          },
                          "Passkey renamed.",
                        );
                      }}
                    >
                      <Input
                        value={renameDraft}
                        onChange={(e) => setRenameDraft(e.target.value)}
                        className="h-8 max-w-xs text-sm"
                        aria-label="Passkey name"
                      />
                      <Button
                        size="sm"
                        variant="outline"
                        type="submit"
                        disabled={busy || !renameDraft.trim()}
                      >
                        Save
                      </Button>
                      <Button
                        size="sm"
                        variant="ghost"
                        type="button"
                        onClick={() => setRenamingId(null)}
                      >
                        Cancel
                      </Button>
                    </form>
                  </li>
                );
              }
              return (
                <SettingItem
                  key={passkey.credential_id}
                  title={passkey.name}
                  meta={`${passkey.backed_up ? "On all your devices" : "On one device"} · added ${formatEpoch(passkey.created_at)} · last used ${formatEpoch(passkey.last_used_at ?? null)}`}
                  actions={
                    <>
                      <Button
                        size="sm"
                        variant="outline"
                        disabled={busy}
                        onClick={() => {
                          setRenamingId(passkey.credential_id);
                          setRenameDraft(passkey.name);
                        }}
                      >
                        Rename
                      </Button>
                      <ConfirmDelete
                        what={passkey.name}
                        description="Browsers that signed in with it are signed out."
                        disabled={busy}
                        onConfirm={() =>
                          void runAction(
                            `delete:${passkey.credential_id}`,
                            async () => {
                              await deletePasskey(passkey.credential_id);
                            },
                            "Passkey removed. Browsers that used it are signed out.",
                          )
                        }
                      />
                    </>
                  }
                />
              );
            })}
          </SettingItems>
        ) : null}
      </SettingGroup>

      <SettingGroup
        label="Sign in another browser or phone"
        description="Scan a code with your phone's camera. It works once, for two minutes."
        actions={
          <Button
            size="sm"
            variant="outline"
            disabled={busy}
            onClick={() =>
              void runAction("issue-qr", async () => {
                const ticket = await createQrSignInTicket();
                setQrTicket(ticket);
              })
            }
          >
            <QrCode className="size-3.5" />
            {qrTicket ? "Get a new QR code" : "Show QR code"}
          </Button>
        }
      >
        {qrTicket ? (
          <div className="flex flex-wrap items-start gap-4 py-4">
            <img
              src={`data:image/svg+xml;charset=utf-8,${encodeURIComponent(qrTicket.svg)}`}
              alt="QR code to sign in to mxr"
              width={180}
              height={180}
              className="rounded-md bg-white p-2"
            />
            <div className="min-w-0 flex-1 basis-52 space-y-3">
              <SettingNote>
                Point your phone's camera at the code, then tap Continue to mxr. {qrSecondsLeft}{" "}
                seconds left.
              </SettingNote>
              <div className="flex flex-wrap gap-2">
                <Button
                  size="sm"
                  variant="outline"
                  onClick={() => {
                    void navigator.clipboard.writeText(qrTicket.url);
                    setNotice({ kind: "ok", text: "Sign-in link copied. It works once." });
                  }}
                >
                  <Copy className="size-3.5" />
                  Copy link
                </Button>
                <Button size="sm" variant="ghost" onClick={() => setQrTicket(null)}>
                  Hide
                </Button>
              </div>
            </div>
          </div>
        ) : null}
      </SettingGroup>

      <SettingGroup
        label="Waiting for approval"
        description="Browsers and computers that asked to use this mailbox."
        actions={
          <Button
            size="icon-sm"
            variant="ghost"
            aria-label="Check for new requests"
            disabled={overviewQuery.isFetching}
            onClick={() => void refreshOverview()}
          >
            <RefreshCw className="size-3.5" />
          </Button>
        }
      >
        {pendingBrowsers.length === 0 && pendingPairings.length === 0 ? (
          <SettingNote className="py-3">Nothing is waiting. New requests appear here.</SettingNote>
        ) : (
          <SettingItems label="Waiting for approval">
            {pendingBrowsers.map((req) => (
              <SettingItem
                key={req.request_id}
                title={req.device_name}
                meta={
                  <>
                    Check that it shows this code:{" "}
                    <code className="font-mono font-semibold text-text-1">{req.code}</code>
                  </>
                }
                actions={
                  <Decision
                    busy={busy}
                    onApprove={() =>
                      void runAction(
                        `approve-browser:${req.request_id}`,
                        async () => {
                          await approveBrowserSignIn(req.request_id);
                        },
                        `Approved ${req.device_name}.`,
                      )
                    }
                    onReject={() =>
                      void runAction(
                        `reject-browser:${req.request_id}`,
                        async () => {
                          await rejectBrowserSignIn(req.request_id);
                        },
                        `Rejected ${req.device_name}.`,
                      )
                    }
                  />
                }
              />
            ))}
            {pendingPairings.map((pairing) => (
              <SettingItem
                key={pairing.request_id}
                title={pairing.name}
                meta={
                  <>
                    Asks to: {formatCapabilities(pairing.capabilities)}. Check that it shows{" "}
                    <code className="font-mono font-semibold text-text-1">
                      {checkCode(pairing.challenge)}
                    </code>
                  </>
                }
                actions={
                  <Decision
                    busy={busy}
                    onApprove={() =>
                      void runAction(
                        `approve-pairing:${pairing.request_id}`,
                        async () => {
                          await approveDevicePairing(pairing.request_id);
                        },
                        `Approved ${pairing.name}.`,
                      )
                    }
                    onReject={() =>
                      void runAction(
                        `reject-pairing:${pairing.request_id}`,
                        async () => {
                          await rejectDevicePairing(pairing.request_id);
                        },
                        `Rejected ${pairing.name}.`,
                      )
                    }
                  />
                }
              />
            ))}
          </SettingItems>
        )}
      </SettingGroup>

      <SettingGroup
        label="Paired computers"
        description="Terminals, apps and browser extensions that can use this mailbox."
      >
        {activeClients.length === 0 ? (
          <SettingNote className="py-3">
            None yet. Run <code>mxr connect</code> on another computer to pair it.
          </SettingNote>
        ) : (
          <SettingItems label="Paired computers">
            {activeClients.map((client) => (
              <SettingItem
                key={client.client_id}
                title={client.name || client.client_id}
                meta={`Can: ${formatCapabilities(client.capabilities)} · paired ${formatEpoch(client.created_at)}`}
                actions={
                  <Button
                    size="sm"
                    variant="outline"
                    disabled={busy}
                    onClick={() =>
                      void runAction(
                        `revoke:${client.client_id}`,
                        async () => {
                          await revokeDeviceClient(client.client_id);
                        },
                        `${client.name || client.client_id} can no longer use this mailbox.`,
                      )
                    }
                  >
                    Remove access
                  </Button>
                }
              />
            ))}
          </SettingItems>
        )}
      </SettingGroup>

      <SettingGroup
        label="This browser"
        actions={
          <Button
            size="sm"
            variant="outline"
            disabled={busy}
            onClick={() =>
              void runAction("sign-out", async () => {
                await signOutBrowserSession();
                window.location.replace("/");
              })
            }
          >
            <LogOut className="size-3.5" />
            Sign out
          </Button>
        }
      />
    </div>
  );
}

function Decision({
  busy,
  onApprove,
  onReject,
}: {
  busy: boolean;
  onApprove: () => void;
  onReject: () => void;
}) {
  return (
    <>
      <Button size="sm" variant="outline" disabled={busy} onClick={onApprove}>
        <Check className="size-3.5" />
        Approve
      </Button>
      <Button size="sm" variant="ghost" disabled={busy} onClick={onReject}>
        Reject
      </Button>
    </>
  );
}
