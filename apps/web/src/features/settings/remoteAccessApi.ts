import "webauthn-polyfills";

import { EXPECTED_IPC_PROTOCOL_VERSION } from "@/lib/protocolCompatibility";

export const PEER_PROTOCOL_HEADER = "x-mxr-protocol";

export interface PasskeyRecord {
  credential_id: string;
  user_id: string;
  name: string;
  aaguid: string;
  device_type: string;
  backed_up: boolean;
  transports: string[];
  created_at: number;
  last_used_at: number | null;
}

export interface PendingBrowserApproval {
  request_id: string;
  code: string;
  device_name: string;
  approved: boolean;
  created_at: number;
  expires_at: number;
}

export interface PendingDevicePairing {
  request_id: string;
  name: string;
  challenge: string;
  capabilities: string[];
  expires_at: number;
  approved: boolean;
  failed_attempts: number;
}

export interface RegisteredDeviceClient {
  client_id: string;
  name: string;
  capabilities: string[];
  created_at: number;
  expires_at: number;
  revoked_at: number | null;
}

export interface RemoteAccessOverview {
  rp_id: string;
  passkeys_supported?: boolean;
  user_id: string;
  passkeys: PasskeyRecord[];
  browser_approvals: PendingBrowserApproval[];
  device_pairings: PendingDevicePairing[];
  clients: RegisteredDeviceClient[];
}

export interface QrSignInTicket {
  url: string;
  svg: string;
  expires_at: number;
}

interface PasskeyStartResponse {
  ceremony_id: string;
  rp_id: string;
  user_id: string;
  options: PublicKeyCredentialCreationOptionsJSON;
}

interface ApiErrorBody {
  error?: string;
  message?: string;
}

type SignalCapablePublicKeyCredential = typeof PublicKeyCredential & {
  getClientCapabilities?: () => Promise<Record<string, boolean | undefined>>;
  parseCreationOptionsFromJSON?: (
    options: PublicKeyCredentialCreationOptionsJSON,
  ) => PublicKeyCredentialCreationOptions;
  signalAllAcceptedCredentials?: (options: {
    rpId: string;
    userId: string;
    allAcceptedCredentialIds: string[];
  }) => Promise<void>;
  signalUnknownCredential?: (options: { rpId: string; credentialId: string }) => Promise<void>;
};

class ApiHttpError extends Error {
  readonly status: number;

  constructor(message: string, status: number) {
    super(message);
    this.name = "ApiHttpError";
    this.status = status;
  }
}

async function apiJson<T>(path: string, init?: RequestInit): Promise<T> {
  const response = await fetch(path, {
    credentials: "same-origin",
    ...init,
    headers: {
      "Content-Type": "application/json",
      [PEER_PROTOCOL_HEADER]: String(EXPECTED_IPC_PROTOCOL_VERSION),
      ...init?.headers,
    },
  });
  if (!response.ok) {
    const body = (await response.json().catch(() => ({}))) as ApiErrorBody;
    throw new ApiHttpError(body.message || `Request failed (${response.status})`, response.status);
  }
  return (await response.json()) as T;
}

export function fetchRemoteAccessOverview(): Promise<RemoteAccessOverview> {
  return apiJson<RemoteAccessOverview>("/api/v1/remote/access/overview", { method: "GET" });
}

export function createQrSignInTicket(): Promise<QrSignInTicket> {
  return apiJson<QrSignInTicket>("/api/v1/remote/access/qr", { method: "POST", body: "{}" });
}

export function renamePasskey(
  credentialId: string,
  name: string,
): Promise<{ passkey: PasskeyRecord }> {
  return apiJson<{ passkey: PasskeyRecord }>(
    `/api/v1/remote/access/passkeys/${encodeURIComponent(credentialId)}`,
    { method: "PUT", body: JSON.stringify({ name }) },
  );
}

export function deletePasskey(credentialId: string): Promise<{ ok: boolean }> {
  return apiJson<{ ok: boolean }>(
    `/api/v1/remote/access/passkeys/${encodeURIComponent(credentialId)}`,
    { method: "DELETE" },
  );
}

export function approveBrowserSignIn(
  requestId: string,
): Promise<{ approval: PendingBrowserApproval }> {
  return apiJson<{ approval: PendingBrowserApproval }>(
    `/api/v1/remote/access/browser-approvals/${encodeURIComponent(requestId)}/approve`,
    { method: "POST", body: "{}" },
  );
}

export function rejectBrowserSignIn(requestId: string): Promise<{ ok: boolean }> {
  return apiJson<{ ok: boolean }>(
    `/api/v1/remote/access/browser-approvals/${encodeURIComponent(requestId)}/reject`,
    { method: "POST", body: "{}" },
  );
}

export function approveDevicePairing(
  requestId: string,
): Promise<{ pairing: PendingDevicePairing }> {
  return apiJson<{ pairing: PendingDevicePairing }>(
    `/api/v1/remote/access/pairings/${encodeURIComponent(requestId)}/approve`,
    { method: "POST", body: "{}" },
  );
}

export function rejectDevicePairing(requestId: string): Promise<{ ok: boolean }> {
  return apiJson<{ ok: boolean }>(
    `/api/v1/remote/access/pairings/${encodeURIComponent(requestId)}/reject`,
    { method: "POST", body: "{}" },
  );
}

export function revokeDeviceClient(clientId: string): Promise<{ client: RegisteredDeviceClient }> {
  return apiJson<{ client: RegisteredDeviceClient }>(
    `/api/v1/remote/access/clients/${encodeURIComponent(clientId)}/revoke`,
    { method: "POST", body: "{}" },
  );
}

export function signOutBrowserSession(): Promise<{ ok: boolean }> {
  return apiJson<{ ok: boolean }>("/api/v1/remote/access/sign-out", {
    method: "POST",
    body: "{}",
  });
}

export function isValidBase64Url(value: string): boolean {
  return (
    typeof value === "string" &&
    value.length > 0 &&
    value.length % 4 !== 1 &&
    /^[A-Za-z0-9_-]+$/.test(value)
  );
}

export async function isPasskeyRegistrationSupported(): Promise<boolean> {
  return Boolean(
    typeof window !== "undefined" &&
    window.PublicKeyCredential &&
    navigator.credentials &&
    typeof navigator.credentials.create === "function",
  );
}

export async function syncAcceptedPasskeys(
  rpId: string,
  userId: string,
  passkeys: PasskeyRecord[],
): Promise<void> {
  if (typeof window === "undefined" || !window.PublicKeyCredential) return;
  const pkc = window.PublicKeyCredential as SignalCapablePublicKeyCredential;
  if (typeof pkc.signalAllAcceptedCredentials !== "function") return;
  const credentialIds = passkeys.map((p) => p.credential_id);
  if (!rpId || !isValidBase64Url(userId) || !credentialIds.every(isValidBase64Url)) {
    return;
  }
  try {
    await pkc.signalAllAcceptedCredentials({
      rpId,
      userId,
      allAcceptedCredentialIds: credentialIds,
    });
  } catch (error) {
    console.warn("SignalAllAcceptedCredentials sync warning:", error);
  }
}

async function signalUnknownPasskey(rpId: string, credentialId: string): Promise<void> {
  if (typeof window === "undefined" || !window.PublicKeyCredential) return;
  const pkc = window.PublicKeyCredential as SignalCapablePublicKeyCredential;
  if (typeof pkc.signalUnknownCredential !== "function") return;
  if (!rpId || !isValidBase64Url(credentialId)) return;
  try {
    await pkc.signalUnknownCredential({ rpId, credentialId });
  } catch (error) {
    console.warn("SignalUnknownCredential sync warning:", error);
  }
}

export async function registerNewPasskey(name?: string): Promise<PasskeyRecord> {
  const start = await apiJson<PasskeyStartResponse>("/api/v1/remote/access/passkeys/start", {
    method: "POST",
    body: "{}",
  });
  const pkc = window.PublicKeyCredential as SignalCapablePublicKeyCredential;
  if (!pkc || typeof pkc.parseCreationOptionsFromJSON !== "function") {
    throw new Error("This browser does not support passkey registration.");
  }
  const publicKey = pkc.parseCreationOptionsFromJSON(start.options);
  let credential: Credential | null;
  try {
    credential = await navigator.credentials.create({ publicKey });
  } catch (error) {
    if (error instanceof DOMException) {
      if (error.name === "InvalidStateError") {
        throw new Error("A passkey for mxr already exists on this authenticator.", {
          cause: error,
        });
      }
      if (error.name === "NotAllowedError" || error.name === "AbortError") {
        throw new Error("Passkey setup was cancelled.", { cause: error });
      }
      if (error.name === "SecurityError") {
        throw new Error("Passkeys require HTTPS on the configured mxr domain.", { cause: error });
      }
    }
    throw new Error("Could not create a passkey in this browser.", { cause: error });
  }
  if (!credential || !("toJSON" in credential) || typeof credential.toJSON !== "function") {
    throw new Error("Passkey response was empty.");
  }
  const encoded = credential.toJSON() as { id?: string };
  try {
    const finish = await apiJson<{ passkey: PasskeyRecord }>(
      "/api/v1/remote/access/passkeys/finish",
      {
        method: "POST",
        body: JSON.stringify({
          ceremony_id: start.ceremony_id,
          name: name?.trim() || undefined,
          credential: encoded,
        }),
      },
    );
    return finish.passkey;
  } catch (error) {
    if (error instanceof ApiHttpError && error.status >= 400 && error.status < 500) {
      const rpId = publicKey.rp.id || start.rp_id;
      if (rpId && typeof encoded.id === "string") {
        await signalUnknownPasskey(rpId, encoded.id);
      }
    }
    throw error;
  }
}
