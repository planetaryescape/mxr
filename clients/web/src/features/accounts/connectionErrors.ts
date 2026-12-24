interface OperationStep {
  ok: boolean;
  detail: string;
}

interface OperationResult {
  ok: boolean;
  summary: string;
  save?: OperationStep | null;
  auth?: OperationStep | null;
  sync?: OperationStep | null;
  send?: OperationStep | null;
}

export function operationFailure(result: OperationResult): string {
  const failed = [result.auth, result.sync, result.send, result.save]
    .filter((step) => step && !step.ok)
    .map((step) => step?.detail);
  return failed.length > 0 ? [...new Set(failed)].join("\n") : result.summary;
}

const EXPLANATIONS: [RegExp, string][] = [
  [
    /does not include one-click|no bundled/i,
    "This copy of mxr has no built-in sign-in for this provider. Install an official release, or use your own Google keys for Gmail.",
  ],
  [
    /invalid_client|invalid client|unauthorized_client/i,
    "The provider did not accept the app keys. Check the client ID and secret. For Google, the application type must be Desktop app.",
  ],
  [
    /accessNotConfigured|has not been used in project|SERVICE_DISABLED/i,
    "The Gmail API is off in your Google project. Turn it on in Google Cloud, then try again.",
  ],
  [
    /AADSTS(65001|90094|90095|50105)|admin(istrator)? (approval|consent)/i,
    "Your organization must approve mxr before you can sign in. Ask your IT administrator to allow it.",
  ],
  [
    /access_denied|declined|denied the consent/i,
    "Access was not approved. Try again and allow access when the sign-in page asks.",
  ],
  [
    /sign-in expired|code expired|expired_token|session not found/i,
    "The sign-in took too long and expired. Try again.",
  ],
  [
    /imap (access )?(is )?(disabled|not enabled)/i,
    "IMAP is off for this mailbox. Turn on IMAP in your provider's mail settings, then try again.",
  ],
  [
    /authenticationfailed|authentication (failed|unsuccessful|credentials invalid)|invalid (credentials|login)|login failed|not accepted|\b535\b|application-specific password/i,
    "The mail server did not accept this username or password. Many providers need an app password instead of your usual one. You can create it in your provider's security settings.",
  ],
  [
    /certificate|tls|ssl|handshake/i,
    "mxr could not make a secure connection to the mail server. Check the server name and port.",
  ],
  [
    /dns|failed to lookup|nodename nor servname|name or service not known|no such host/i,
    "mxr could not find the mail server. Check your internet connection and the server name.",
  ],
  [
    /timed? ?out|connection (refused|reset|error)|unreachable|network|failed to fetch/i,
    "The mail server did not answer. Check your internet connection, the server name and the port.",
  ],
];

export function explainConnectionError(raw: string): string {
  return (
    EXPLANATIONS.find(([pattern]) => pattern.test(raw))?.[1] ??
    "mxr could not connect this account. The details below say why."
  );
}
