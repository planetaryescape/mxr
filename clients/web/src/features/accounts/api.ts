import { mxr } from "@/api/client";
import type { components } from "@/api/generated";

export type AccountConfig = components["schemas"]["AccountConfigData"];

export type AccountDiscovery = components["schemas"]["AccountDiscoveryData"];

export type AuthSession = components["schemas"]["AuthSessionData"];

export function fetchAccounts() {
  return mxr().get("/api/v1/platform/accounts");
}

export function discoverAccountSettings(email: string) {
  return mxr().post("/api/v1/platform/accounts/discover", { body: { email } });
}

export function testAccount(account: AccountConfig) {
  return mxr().post("/api/v1/platform/accounts/test", { body: account });
}

export function upsertAccount(account: AccountConfig) {
  return mxr().post("/api/v1/platform/accounts/upsert", { body: account });
}

export function setDefaultAccount(key: string) {
  return mxr().post("/api/v1/platform/accounts/default", { body: { key } });
}

export function repairAccount(account: AccountConfig) {
  return mxr().post("/api/v1/platform/accounts/repair", { body: account });
}

export function disableAccount(key: string) {
  return mxr().post("/api/v1/platform/accounts/{key}/disable", {
    params: { path: { key } },
  });
}

export function removeAccount(key: string, purgeLocalData = false) {
  return mxr().del("/api/v1/platform/accounts/{key}", {
    params: { path: { key }, query: { purge_local_data: purgeLocalData } },
  });
}

function authFlowForAccount(account: AccountConfig): "auto" | "device" {
  const syncType = (account.sync as { type?: string } | undefined)?.type;
  return syncType === "outlook_personal" || syncType === "outlook_work" ? "device" : "auto";
}

export function startAuthSession(account: AccountConfig, reauthorize = false) {
  return mxr().post("/api/v1/platform/auth/sessions/start", {
    body: { account, reauthorize, flow: authFlowForAccount(account) },
  });
}

export function fetchAuthSession(sessionId: string) {
  return mxr().get("/api/v1/platform/auth/sessions/{session_id}", {
    params: { path: { session_id: sessionId } },
  });
}

export function completeAuthSession(sessionId: string) {
  return mxr().post("/api/v1/platform/auth/sessions/{session_id}/complete", {
    params: { path: { session_id: sessionId } },
    body: { save_account: true },
  });
}

export function cancelAuthSession(sessionId: string) {
  return mxr().post("/api/v1/platform/auth/sessions/{session_id}/cancel", {
    params: { path: { session_id: sessionId } },
  });
}

export function fetchAccountAddresses(accountId: string) {
  return mxr().get("/api/v1/platform/accounts/{account_id}/addresses", {
    params: { path: { account_id: accountId } },
  });
}

export function addAccountAddress(accountId: string, email: string, primary = false) {
  return mxr().post("/api/v1/platform/accounts/{account_id}/addresses", {
    params: { path: { account_id: accountId } },
    body: { email, primary },
  });
}

export function removeAccountAddress(accountId: string, email: string) {
  return mxr().post("/api/v1/platform/accounts/{account_id}/addresses/remove", {
    params: { path: { account_id: accountId } },
    body: { email },
  });
}

export function setPrimaryAccountAddress(accountId: string, email: string) {
  return mxr().post("/api/v1/platform/accounts/{account_id}/addresses/primary", {
    params: { path: { account_id: accountId } },
    body: { email },
  });
}

export interface GmailCustomCredentials {
  clientId: string;
  clientSecret: string;
}

function tokenRefSegment(raw: string): string {
  const encoded = encodeURIComponent(raw).replace(/\*/g, "%2A").replace(/\./g, "%2E");
  return encoded.length > 0 ? encoded : "account";
}

export function gmailAccountConfig(email: string, custom?: GmailCustomCredentials): AccountConfig {
  const safe = email || "gmail";
  const safeRef = tokenRefSegment(safe);
  const clientId = custom?.clientId.trim() ?? "";
  const clientSecret = custom?.clientSecret.trim() ?? "";
  const useCustom = clientId.length > 0 && clientSecret.length > 0;
  const clientTag = tokenRefSegment(clientId).slice(0, 32);
  return {
    key: `gmail-${safe}`,
    name: safe,
    email: safe,
    enabled: true,
    is_default: false,
    sync: {
      type: "gmail",
      credential_source: useCustom ? "custom" : "bundled",
      client_id: useCustom ? clientId : "",
      client_secret: useCustom ? clientSecret : null,
      token_ref: useCustom ? `gmail-custom-${safeRef}-${clientTag}` : `gmail-${safeRef}`,
    },
    send: { type: "gmail" },
  };
}

export function outlookAccountConfig(email: string): AccountConfig {
  const safe = email || "outlook";
  const safeRef = tokenRefSegment(safe);
  return {
    key: `outlook-${safe}`,
    name: safe,
    email: safe,
    enabled: true,
    is_default: false,
    sync: { type: "outlook_personal", client_id: null, token_ref: `outlook-${safeRef}` },
    send: { type: "outlook_personal", client_id: null, token_ref: `outlook-${safeRef}` },
  };
}

export function outlookWorkAccountConfig(email: string): AccountConfig {
  const safe = email || "outlook-work";
  const safeRef = tokenRefSegment(safe);
  return {
    key: `outlook-work-${safe}`,
    name: safe,
    email: safe,
    enabled: true,
    is_default: false,
    sync: { type: "outlook_work", client_id: null, token_ref: `outlook-work-${safeRef}` },
    send: { type: "outlook_work", client_id: null, token_ref: `outlook-work-${safeRef}` },
  };
}

export interface ImapAccountInput {
  name: string;
  email: string;
  imapHost: string;
  imapPort: number;
  imapTlsMode?: components["schemas"]["TlsMode"];
  imapMaxConnections: number;
  smtpHost: string;
  smtpPort: number;
  smtpTlsMode?: components["schemas"]["TlsMode"];
  username: string;
  imapUsername: string;
  smtpUsername: string;
  password: string;
  smtpPassword: string;
}

export function imapAccountConfig(input: ImapAccountInput): AccountConfig {
  const imapUsername = input.imapUsername?.trim() || input.username;
  const smtpUsername = input.smtpUsername?.trim() || input.username;
  const separateSmtpPassword = Boolean(input.smtpPassword && input.smtpPassword.length > 0);
  const imapPasswordRef = `imap:${input.email}`;
  const smtpPasswordRef = separateSmtpPassword ? `smtp:${input.email}` : imapPasswordRef;
  const smtpPassword = separateSmtpPassword
    ? (input.smtpPassword ?? input.password)
    : input.password;
  return {
    key: `imap-${input.email}`,
    name: input.name || input.email,
    email: input.email,
    enabled: true,
    is_default: false,
    sync: {
      type: "imap",
      host: input.imapHost,
      port: input.imapPort,
      username: imapUsername,
      password_ref: imapPasswordRef,
      password: input.password,
      auth_required: true,
      use_tls: true,
      tls_mode: input.imapTlsMode,
      max_connections: input.imapMaxConnections,
    },
    send: {
      type: "smtp",
      host: input.smtpHost,
      port: input.smtpPort,
      username: smtpUsername,
      password_ref: smtpPasswordRef,
      password: smtpPassword,
      auth_required: true,
      use_tls: true,
      tls_mode: input.smtpTlsMode,
    },
  };
}

export interface AccountIdentityInput {
  color?: components["schemas"]["AccountColor"];
  tag?: string;
}

export function setAccountIdentity(key: string, identity: AccountIdentityInput) {
  return mxr().post("/api/v1/platform/accounts/{key}/identity", {
    params: { path: { key } },
    body: identity,
  });
}
