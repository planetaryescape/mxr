import "webauthn-polyfills";

import { mxr } from "@/api/client";
import { clearAllUnsavedDraftCopies } from "@/features/compose/session/unsavedDraftText";
import { isBridgeRequestError, type Schemas } from "mxr-sdk";

export type PasskeyRecord = Schemas["RemotePasskeyRecord"];
export type PendingBrowserApproval = Schemas["PendingBrowserApproval"];
export type PendingDevicePairing = Schemas["PendingPairing"];
export type RegisteredDeviceClient = Schemas["RegisteredClient"];
export type RemoteAccessOverview = Schemas["RemoteAccessOverviewResponse"];
export type QrSignInTicket = Schemas["RemoteQrTicketResponse"];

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

export function fetchRemoteAccessOverview(): Promise<RemoteAccessOverview> {
  return mxr().get("/api/v1/remote/access/overview");
}

export function createQrSignInTicket(): Promise<QrSignInTicket> {
  return mxr().post("/api/v1/remote/access/qr");
}

export function renamePasskey(
  credentialId: string,
  name: string,
): Promise<{ passkey: PasskeyRecord }> {
  return mxr().put("/api/v1/remote/access/passkeys/{id}", {
    params: { path: { id: credentialId } },
    body: { name },
  });
}

export function deletePasskey(credentialId: string): Promise<{ ok: boolean }> {
  return mxr().del("/api/v1/remote/access/passkeys/{id}", {
    params: { path: { id: credentialId } },
  });
}

export function approveBrowserSignIn(
  requestId: string,
): Promise<{ approval: PendingBrowserApproval }> {
  return mxr().post("/api/v1/remote/access/browser-approvals/{id}/approve", {
    params: { path: { id: requestId } },
  });
}

export function rejectBrowserSignIn(requestId: string): Promise<{ ok: boolean }> {
  return mxr().post("/api/v1/remote/access/browser-approvals/{id}/reject", {
    params: { path: { id: requestId } },
  });
}

export function approveDevicePairing(
  requestId: string,
): Promise<{ pairing: PendingDevicePairing }> {
  return mxr().post("/api/v1/remote/access/pairings/{id}/approve", {
    params: { path: { id: requestId } },
  });
}

export function rejectDevicePairing(requestId: string): Promise<{ ok: boolean }> {
  return mxr().post("/api/v1/remote/access/pairings/{id}/reject", {
    params: { path: { id: requestId } },
  });
}

export function revokeDeviceClient(clientId: string): Promise<{ client: RegisteredDeviceClient }> {
  return mxr().post("/api/v1/remote/access/clients/{id}/revoke", {
    params: { path: { id: clientId } },
  });
}

export function signOutBrowserSession(): Promise<{ ok: boolean }> {
  clearAllUnsavedDraftCopies();
  return mxr().post("/api/v1/remote/access/sign-out");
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
  const start = await mxr().post("/api/v1/remote/access/passkeys/start");
  const pkc = window.PublicKeyCredential as SignalCapablePublicKeyCredential;
  if (!pkc || typeof pkc.parseCreationOptionsFromJSON !== "function") {
    throw new Error("This browser does not support passkey registration.");
  }
  const publicKey = pkc.parseCreationOptionsFromJSON(
    start.options as unknown as PublicKeyCredentialCreationOptionsJSON,
  );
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
  const encoded = credential.toJSON() as Record<string, unknown>;
  try {
    const finish = await mxr().post("/api/v1/remote/access/passkeys/finish", {
      body: {
        ceremony_id: start.ceremony_id,
        name: name?.trim() || undefined,
        credential: encoded,
      },
    });
    return finish.passkey;
  } catch (error) {
    if (isBridgeRequestError(error) && error.status >= 400 && error.status < 500) {
      const rpId = publicKey.rp.id || start.rp_id;
      if (rpId && typeof encoded.id === "string") {
        await signalUnknownPasskey(rpId, encoded.id);
      }
    }
    throw error;
  }
}
