import { apiFetch } from "@/api/client";
import type { components } from "@/api/generated";
import type { RuntimeAccount } from "@/features/compose/api";

export interface AccountConfig {
  key: string;
  name: string;
  email: string;
  enabled: boolean;
  is_default: boolean;
  sync?: unknown;
  send?: unknown;
}

export interface AccountAddress {
  email: string;
  is_primary?: boolean;
  created_at?: string;
}

export interface AuthSession {
  session_id: string;
  state: "starting" | "waiting_for_user" | "authorized" | "failed" | "cancelled" | string;
  auth_url?: string;
  user_code?: string;
  verification_uri?: string;
  poll_interval_secs?: number;
  message?: string;
  error?: string;
}

export function fetchAccounts() {
  return apiFetch<{ accounts: RuntimeAccount[] }>("/api/v1/platform/accounts");
}

export function testAccount(account: AccountConfig) {
  return apiFetch<{ result: { ok: boolean; summary: string; [key: string]: unknown } }>(
    "/api/v1/platform/accounts/test",
    {
      method: "POST",
      body: account,
    },
  );
}

export function upsertAccount(account: AccountConfig) {
  return apiFetch<{ result: { ok: boolean; summary: string; [key: string]: unknown } }>(
    "/api/v1/platform/accounts/upsert",
    {
      method: "POST",
      body: account,
    },
  );
}

export function setDefaultAccount(key: string) {
  return apiFetch<unknown>("/api/v1/platform/accounts/default", { method: "POST", body: { key } });
}

export function repairAccount(account: AccountConfig): Promise<{ ok: boolean }> {
  return apiFetch<{ ok: boolean }>("/api/v1/platform/accounts/repair", {
    method: "POST",
    body: account,
  });
}

export function disableAccount(key: string) {
  return apiFetch<unknown>(`/api/v1/platform/accounts/${encodeURIComponent(key)}/disable`, {
    method: "POST",
  });
}

export function removeAccount(key: string, purgeLocalData = false) {
  return apiFetch<unknown>(
    `/api/v1/platform/accounts/${encodeURIComponent(key)}?purge_local_data=${purgeLocalData}`,
    { method: "DELETE" },
  );
}

function authFlowForAccount(account: AccountConfig): "auto" | "device" {
  const syncType = (account.sync as { type?: string } | undefined)?.type;
  return syncType === "outlook_personal" || syncType === "outlook_work" ? "device" : "auto";
}

export function startAuthSession(account: AccountConfig, reauthorize = false) {
  return apiFetch<{ session: AuthSession }>("/api/v1/platform/auth/sessions/start", {
    method: "POST",
    body: { account, reauthorize, flow: authFlowForAccount(account) },
  });
}

export function fetchAuthSession(sessionId: string) {
  return apiFetch<{ session: AuthSession }>(
    `/api/v1/platform/auth/sessions/${encodeURIComponent(sessionId)}`,
  );
}

export function completeAuthSession(sessionId: string) {
  return apiFetch<{ session: AuthSession }>(
    `/api/v1/platform/auth/sessions/${encodeURIComponent(sessionId)}/complete`,
    {
      method: "POST",
      body: { save_account: true },
    },
  );
}

export function cancelAuthSession(sessionId: string) {
  return apiFetch<unknown>(
    `/api/v1/platform/auth/sessions/${encodeURIComponent(sessionId)}/cancel`,
    { method: "POST" },
  );
}

export function fetchAccountAddresses(accountId: string) {
  return apiFetch<{ addresses: AccountAddress[] }>(
    `/api/v1/platform/accounts/${accountId}/addresses`,
  );
}

export function addAccountAddress(accountId: string, email: string, primary = false) {
  return apiFetch<unknown>(`/api/v1/platform/accounts/${accountId}/addresses`, {
    method: "POST",
    body: { email, primary },
  });
}

export function removeAccountAddress(accountId: string, email: string) {
  return apiFetch<unknown>(`/api/v1/platform/accounts/${accountId}/addresses/remove`, {
    method: "POST",
    body: { email },
  });
}

export function setPrimaryAccountAddress(accountId: string, email: string) {
  return apiFetch<unknown>(`/api/v1/platform/accounts/${accountId}/addresses/primary`, {
    method: "POST",
    body: { email },
  });
}

export interface GmailCustomCredentials {
  clientId: string;
  clientSecret: string;
}

function tokenRefSegment(raw: string): string {
  const cleaned = raw.replace(/[^a-zA-Z0-9._@-]/g, "_").replace(/\.{2,}/g, "_");
  return cleaned.length > 0 && cleaned !== "." ? cleaned : "account";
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
    is_default: true,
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
    is_default: true,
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
    is_default: true,
    sync: { type: "outlook_work", client_id: null, token_ref: `outlook-work-${safeRef}` },
    send: { type: "outlook_work", client_id: null, token_ref: `outlook-work-${safeRef}` },
  };
}

export function imapAccountConfig(input: {
  name: string;
  email: string;
  imapHost: string;
  imapPort: number;
  imapMaxConnections: number;
  smtpHost: string;
  smtpPort: number;
  username: string;
  imapUsername?: string;
  smtpUsername?: string;
  password: string;
  smtpPassword?: string;
}): AccountConfig {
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
    is_default: true,
    sync: {
      type: "imap",
      host: input.imapHost,
      port: input.imapPort,
      username: imapUsername,
      password_ref: imapPasswordRef,
      password: input.password,
      auth_required: true,
      use_tls: true,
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
    },
  };
}

export interface AccountIdentityInput {
  color?: components["schemas"]["AccountColor"];
  tag?: string;
}

export function setAccountIdentity(key: string, identity: AccountIdentityInput) {
  return apiFetch<{
    kind: "AccountOperation";
    result: components["schemas"]["AccountOperationResult"];
  }>(`/api/v1/platform/accounts/${encodeURIComponent(key)}/identity`, {
    method: "POST",
    body: identity,
  });
}
