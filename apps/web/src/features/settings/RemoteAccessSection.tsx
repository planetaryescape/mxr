import { useQuery, useQueryClient } from "@tanstack/react-query";
import { Check, Copy, KeyRound, LogOut, Pencil, QrCode, RefreshCw, Trash2, X } from "lucide-react";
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
import { Alert } from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { useBridgeToken } from "@/hooks/useBridgeToken";

function formatEpoch(epoch: number | null): string {
  if (!epoch) return "Never";
  return new Date(epoch * 1000).toLocaleDateString(undefined, {
    year: "numeric",
    month: "short",
    day: "numeric",
  });
}

function formatCapabilities(caps: string[]): string {
  const labels: Record<string, string> = {
    mail_read: "Read",
    mail_send: "Send",
    mail_triage: "Triage",
    mail_ai: "AI",
    remote_admin: "Manage devices",
  };
  return caps.map((c) => labels[c] ?? c).join(", ");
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
      <div className="space-y-3">
        <p className="max-w-prose text-sm text-muted-foreground">
          Passkeys, QR sign-in, and in-browser device approvals are available when you open mxr
          through its HTTPS gateway.
        </p>
      </div>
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

  return (
    <div className="space-y-8">
      {notice ? (
        <Alert variant={notice.kind === "error" ? "destructive" : "default"} className="text-xs">
          {notice.text}
        </Alert>
      ) : null}

      {overviewQuery.isError ? (
        <Alert variant="destructive" className="text-xs">
          {overviewQuery.error instanceof Error
            ? overviewQuery.error.message
            : "Could not load remote access settings."}
        </Alert>
      ) : null}

      <section className="space-y-3">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div>
            <h3 className="text-sm font-medium">Passkeys</h3>
            <p className="text-xs text-muted-foreground">
              Sign in on any browser or phone with Touch ID, Face ID, 1Password, or a security key.
            </p>
          </div>
          {passkeySupported && data?.passkeys_supported !== false ? (
            <Button
              size="sm"
              disabled={busyKey !== null}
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
              <KeyRound className="mr-1.5 size-3.5" />
              {busyKey === "register-passkey" ? "Waiting for passkey…" : "Add passkey"}
            </Button>
          ) : null}
        </div>

        {data && data.passkeys.length === 0 ? (
          <p className="border border-border/60 p-3 text-xs text-muted-foreground">
            No passkeys registered yet. Add one here so you never need a connection code again.
          </p>
        ) : null}

        {data && data.passkeys.length > 0 ? (
          <div className="divide-y divide-border/60 border border-border/60">
            {data.passkeys.map((passkey) => {
              const isEditing = renamingId === passkey.credential_id;
              return (
                <div
                  key={passkey.credential_id}
                  className="flex flex-wrap items-center justify-between gap-3 p-3"
                >
                  <div className="min-w-0 flex-1 space-y-1">
                    {isEditing ? (
                      <form
                        className="flex items-center gap-2"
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
                          className="h-8 max-w-xs text-xs"
                          aria-label="Passkey name"
                        />
                        <Button
                          size="sm"
                          type="submit"
                          disabled={busyKey !== null || !renameDraft.trim()}
                        >
                          Save
                        </Button>
                        <Button
                          size="sm"
                          variant="outline"
                          type="button"
                          onClick={() => setRenamingId(null)}
                        >
                          Cancel
                        </Button>
                      </form>
                    ) : (
                      <div className="flex flex-wrap items-center gap-2">
                        <span className="text-sm font-medium">{passkey.name}</span>
                        <span className="rounded-md border border-border px-1.5 py-0.5 text-xs text-muted-foreground">
                          {passkey.backed_up ? "Synced" : "This device"}
                        </span>
                      </div>
                    )}
                    <p className="text-xs text-muted-foreground">
                      Added {formatEpoch(passkey.created_at)} · Last used{" "}
                      {formatEpoch(passkey.last_used_at ?? null)}
                    </p>
                  </div>
                  {!isEditing ? (
                    <div className="flex items-center gap-1.5">
                      <Button
                        size="sm"
                        variant="outline"
                        disabled={busyKey !== null}
                        onClick={() => {
                          setRenamingId(passkey.credential_id);
                          setRenameDraft(passkey.name);
                        }}
                      >
                        <Pencil className="mr-1 size-3" />
                        Rename
                      </Button>
                      <Button
                        size="sm"
                        variant="outline"
                        disabled={busyKey !== null}
                        onClick={() =>
                          void runAction(
                            `delete:${passkey.credential_id}`,
                            async () => {
                              await deletePasskey(passkey.credential_id);
                            },
                            "Passkey removed and its browser sessions ended.",
                          )
                        }
                      >
                        <Trash2 className="mr-1 size-3" />
                        Delete
                      </Button>
                    </div>
                  ) : null}
                </div>
              );
            })}
          </div>
        ) : null}
      </section>

      <section className="space-y-3 border-t border-border/60 pt-6">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div>
            <h3 className="text-sm font-medium">Sign in another browser or phone</h3>
            <p className="text-xs text-muted-foreground">
              Scan a single-use QR code from your phone camera. The link expires in two minutes.
            </p>
          </div>
          <Button
            size="sm"
            variant="outline"
            disabled={busyKey !== null}
            onClick={() =>
              void runAction("issue-qr", async () => {
                const ticket = await createQrSignInTicket();
                setQrTicket(ticket);
              })
            }
          >
            <QrCode className="mr-1.5 size-3.5" />
            {qrTicket ? "Refresh QR code" : "Show QR code"}
          </Button>
        </div>

        {qrTicket ? (
          <div className="flex flex-wrap items-start gap-4 border border-border/60 p-4">
            <img
              src={`data:image/svg+xml;charset=utf-8,${encodeURIComponent(qrTicket.svg)}`}
              alt="QR code to sign in to mxr"
              width={180}
              height={180}
              className="border border-border bg-white p-2"
            />
            <div className="min-w-0 flex-1 space-y-2">
              <p className="text-xs text-muted-foreground">
                Point your phone camera at this code and tap Continue to mxr. Valid for{" "}
                {qrSecondsLeft}s.
              </p>
              <div className="flex flex-wrap gap-2">
                <Button
                  size="sm"
                  variant="outline"
                  onClick={() => {
                    void navigator.clipboard.writeText(qrTicket.url);
                    setNotice({ kind: "ok", text: "Single-use sign-in link copied." });
                  }}
                >
                  <Copy className="mr-1.5 size-3" />
                  Copy link
                </Button>
                <Button size="sm" variant="outline" onClick={() => setQrTicket(null)}>
                  Hide
                </Button>
              </div>
            </div>
          </div>
        ) : null}
      </section>

      <section className="space-y-3 border-t border-border/60 pt-6">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div>
            <h3 className="text-sm font-medium">Pending approvals</h3>
            <p className="text-xs text-muted-foreground">
              Approve browsers waiting on the sign-in screen or new machines running{" "}
              <code>mxr connect</code>.
            </p>
          </div>
          <Button
            size="sm"
            variant="outline"
            disabled={overviewQuery.isFetching}
            onClick={() => void refreshOverview()}
          >
            <RefreshCw className="mr-1.5 size-3" />
            Refresh
          </Button>
        </div>

        {pendingBrowsers.length === 0 && pendingPairings.length === 0 ? (
          <p className="text-xs text-muted-foreground">No pending sign-in or device requests.</p>
        ) : (
          <div className="divide-y divide-border/60 border border-border/60">
            {pendingBrowsers.map((req) => (
              <div
                key={req.request_id}
                className="flex flex-wrap items-center justify-between gap-3 p-3"
              >
                <div className="space-y-0.5">
                  <div className="flex items-center gap-2">
                    <span className="text-sm font-medium">{req.device_name}</span>
                    <code className="rounded-md border border-border px-1.5 py-0.5 font-mono text-xs font-semibold">
                      {req.code}
                    </code>
                  </div>
                  <p className="text-xs text-muted-foreground">Browser sign-in request</p>
                </div>
                <div className="flex items-center gap-1.5">
                  <Button
                    size="sm"
                    disabled={busyKey !== null}
                    onClick={() =>
                      void runAction(
                        `approve-browser:${req.request_id}`,
                        async () => {
                          await approveBrowserSignIn(req.request_id);
                        },
                        `Approved ${req.device_name}.`,
                      )
                    }
                  >
                    <Check className="mr-1 size-3" />
                    Approve
                  </Button>
                  <Button
                    size="sm"
                    variant="outline"
                    disabled={busyKey !== null}
                    onClick={() =>
                      void runAction(
                        `reject-browser:${req.request_id}`,
                        async () => {
                          await rejectBrowserSignIn(req.request_id);
                        },
                        `Rejected ${req.device_name}.`,
                      )
                    }
                  >
                    <X className="mr-1 size-3" />
                    Reject
                  </Button>
                </div>
              </div>
            ))}
            {pendingPairings.map((pairing) => (
              <div
                key={pairing.request_id}
                className="flex flex-wrap items-center justify-between gap-3 p-3"
              >
                <div className="space-y-0.5">
                  <div className="text-sm font-medium">{pairing.name}</div>
                  <p className="text-xs text-muted-foreground">
                    CLI or app pairing · {formatCapabilities(pairing.capabilities)} · Challenge{" "}
                    <code className="font-mono">{pairing.challenge.slice(0, 12)}</code>
                  </p>
                </div>
                <div className="flex items-center gap-1.5">
                  <Button
                    size="sm"
                    disabled={busyKey !== null}
                    onClick={() =>
                      void runAction(
                        `approve-pairing:${pairing.request_id}`,
                        async () => {
                          await approveDevicePairing(pairing.request_id);
                        },
                        `Approved ${pairing.name}.`,
                      )
                    }
                  >
                    <Check className="mr-1 size-3" />
                    Approve
                  </Button>
                  <Button
                    size="sm"
                    variant="outline"
                    disabled={busyKey !== null}
                    onClick={() =>
                      void runAction(
                        `reject-pairing:${pairing.request_id}`,
                        async () => {
                          await rejectDevicePairing(pairing.request_id);
                        },
                        `Rejected ${pairing.name}.`,
                      )
                    }
                  >
                    <X className="mr-1 size-3" />
                    Reject
                  </Button>
                </div>
              </div>
            ))}
          </div>
        )}
      </section>

      <section className="space-y-3 border-t border-border/60 pt-6">
        <div>
          <h3 className="text-sm font-medium">Paired CLI and app devices</h3>
          <p className="text-xs text-muted-foreground">
            Computers and extensions paired with <code>mxr connect</code>.
          </p>
        </div>
        {activeClients.length === 0 ? (
          <p className="text-xs text-muted-foreground">No paired CLI devices.</p>
        ) : (
          <div className="divide-y divide-border/60 border border-border/60">
            {activeClients.map((client) => (
              <div
                key={client.client_id}
                className="flex flex-wrap items-center justify-between gap-3 p-3"
              >
                <div className="space-y-0.5">
                  <div className="text-sm font-medium">{client.name || client.client_id}</div>
                  <p className="text-xs text-muted-foreground">
                    {formatCapabilities(client.capabilities)} · Paired{" "}
                    {formatEpoch(client.created_at)}
                  </p>
                </div>
                <Button
                  size="sm"
                  variant="outline"
                  disabled={busyKey !== null}
                  onClick={() =>
                    void runAction(
                      `revoke:${client.client_id}`,
                      async () => {
                        await revokeDeviceClient(client.client_id);
                      },
                      `Revoked ${client.name || client.client_id}.`,
                    )
                  }
                >
                  Revoke
                </Button>
              </div>
            ))}
          </div>
        )}
      </section>

      <section className="flex flex-wrap items-center justify-between gap-3 border-t border-border/60 pt-6">
        <div>
          <h3 className="text-sm font-medium">This browser session</h3>
          <p className="text-xs text-muted-foreground">
            End the cookie session on this browser and return to the sign-in screen.
          </p>
        </div>
        <Button
          size="sm"
          variant="outline"
          disabled={busyKey !== null}
          onClick={() =>
            void runAction("sign-out", async () => {
              await signOutBrowserSession();
              window.location.replace("/");
            })
          }
        >
          <LogOut className="mr-1.5 size-3.5" />
          Sign out
        </Button>
      </section>
    </div>
  );
}
