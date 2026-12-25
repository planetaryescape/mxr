import { useMutation, useQuery } from "@tanstack/react-query";
import { ExternalLink as ExternalLinkIcon, KeyRound, LogIn } from "lucide-react";
import { useCallback, useEffect, useRef, useState } from "react";
import { toast } from "sonner";

import { Button } from "@/components/ui/button";
import {
  cancelAuthSession,
  completeAuthSession,
  fetchAuthSession,
  gmailAccountConfig,
  outlookAccountConfig,
  outlookWorkAccountConfig,
  startAuthSession,
  type GmailCustomCredentials,
} from "@/features/accounts/api";
import { describeAuthSession, isTerminalAuthState } from "@/features/accounts/authSession";

import { ChoiceTiles, type ChoiceTile } from "./ChoiceTiles";
import { ConnectionError, ExternalLink, Text } from "./fields";
import { providerLabel, type OauthProvider } from "./providers";

const PERSONAL_MODE_URL = "https://console.cloud.google.com/auth/overview/personal";
const GMAIL_API_URL = "https://console.cloud.google.com/apis/library/gmail.googleapis.com";

type GoogleKeys = "mxr" | "own";

const GOOGLE_KEY_TILES: readonly ChoiceTile<GoogleKeys>[] = [
  {
    id: "mxr",
    label: "Use mxr\u2019s Google app",
    description: "The quickest way. Google warns you because it has not verified mxr yet.",
    Icon: LogIn,
  },
  {
    id: "own",
    label: "Use your own Google app",
    description:
      "Paste your own client ID and secret. Quota and access stay in your own Google project.",
    Icon: KeyRound,
  },
];

function openExternal(url: string) {
  window.open(url, "_blank", "noopener,noreferrer");
}

function copy(text: string, success: string) {
  if (!navigator.clipboard) {
    toast.error("Copy is unavailable in this browser");
    return;
  }
  navigator.clipboard
    .writeText(text)
    .then(() => toast.success(success))
    .catch((error: Error) => toast.error("Copy failed", { description: error.message }));
}

export function OauthSignIn({
  provider,
  email,
  onConnected,
  onBack,
  onChooseProvider,
}: {
  provider: OauthProvider;
  email: string;
  onConnected: () => void;
  onBack: () => void;
  onChooseProvider: () => void;
}) {
  const label = providerLabel(provider);
  const [sessionId, setSessionId] = useState<string | null>(null);
  const [choice, setChoice] = useState<GoogleKeys>("mxr");
  const [keys, setKeys] = useState<GmailCustomCredentials>({ clientId: "", clientSecret: "" });
  const openedSession = useRef<string | null>(null);
  const completedSession = useRef<string | null>(null);
  const autoStarted = useRef(false);

  const authSession = useQuery({
    queryKey: ["auth-session", sessionId],
    queryFn: () => fetchAuthSession(sessionId ?? ""),
    enabled: Boolean(sessionId),
    refetchInterval: (query) => {
      const state = query.state.data?.session.state;
      if (state && isTerminalAuthState(state)) return false;
      const secs = query.state.data?.session.poll_interval_secs;
      return secs ? secs * 1000 : 1500;
    },
  });
  const startAuth = useMutation({
    mutationFn: (custom?: GmailCustomCredentials) => {
      if (provider === "gmail") {
        return startAuthSession(gmailAccountConfig(email, custom), Boolean(custom));
      }
      return startAuthSession(
        provider === "outlook_work" ? outlookWorkAccountConfig(email) : outlookAccountConfig(email),
      );
    },
    onSuccess: (result) => setSessionId(result.session.session_id),
  });
  const completeAuth = useMutation({
    mutationFn: async (id: string) => {
      const response = await completeAuthSession(id);
      if (response.session.state !== "authorized") {
        throw new Error(response.session.error || "Could not save the account");
      }
      return response;
    },
    onSuccess: onConnected,
  });
  const cancelAuth = useMutation({ mutationFn: cancelAuthSession });

  const session = authSession.data?.session;
  const signInUrl = session?.verification_uri ?? session?.auth_url;
  const status = describeAuthSession(session, label);
  const failure =
    startAuth.error?.message ??
    completeAuth.error?.message ??
    authSession.error?.message ??
    (session?.state === "failed" || session?.state === "cancelled"
      ? (session.error ?? status.text)
      : undefined);
  const signingIn = !failure && (startAuth.isPending || Boolean(sessionId));

  const { mutate: start, reset: resetStart } = startAuth;
  const { mutate: complete, reset: resetComplete } = completeAuth;

  const begin = useCallback(
    (custom?: GmailCustomCredentials) => {
      setSessionId(null);
      resetComplete();
      resetStart();
      start(custom);
    },
    [resetComplete, resetStart, start],
  );

  useEffect(() => {
    if (provider === "gmail" || autoStarted.current) return;
    autoStarted.current = true;
    begin();
  }, [begin, provider]);

  useEffect(() => {
    if (!session?.auth_url || session.user_code || isTerminalAuthState(session.state)) return;
    if (openedSession.current === session.session_id) return;
    openedSession.current = session.session_id;
    openExternal(session.auth_url);
  }, [session]);

  useEffect(() => {
    if (session?.state !== "authorized" || completedSession.current === session.session_id) return;
    completedSession.current = session.session_id;
    complete(session.session_id);
  }, [complete, session]);

  function leave(next: () => void) {
    if (!sessionId || failure) {
      next();
      return;
    }
    cancelAuth.mutate(sessionId, {
      onSuccess: next,
      onError: (error) => toast.error("Cancel failed", { description: error.message }),
    });
  }

  return (
    <section>
      {failure ? <ConnectionError raw={failure} /> : null}
      {signingIn ? (
        <div>
          <p role="status" className="text-sm text-muted-foreground">
            {session?.state === "authorized"
              ? "Access approved. Saving your account…"
              : status.text}
          </p>
          {session?.user_code ? (
            <div className="mt-3 font-mono text-3xl tracking-widest text-primary">
              {session.user_code}
            </div>
          ) : null}
          {provider === "gmail" && !startAuth.variables && session?.state !== "authorized" ? (
            <GoogleWarningSteps />
          ) : null}
          {signInUrl && session && !isTerminalAuthState(session.state) ? (
            <div className="mt-4 flex flex-wrap items-center gap-2">
              <Button
                size="sm"
                onClick={() => {
                  if (session.user_code) copy(session.user_code, "Code copied");
                  openExternal(signInUrl);
                }}
              >
                <ExternalLinkIcon className="size-3" />
                {session.user_code ? `Copy code and open ${label}` : `Open ${label} again`}
              </Button>
              <Button
                variant="ghost"
                size="sm"
                onClick={() => copy(signInUrl, "Sign-in link copied")}
              >
                Copy sign-in link
              </Button>
            </div>
          ) : null}
        </div>
      ) : provider === "gmail" ? (
        <GoogleStart
          email={email}
          choice={choice}
          onChoiceChange={setChoice}
          keys={keys}
          onKeysChange={setKeys}
          onStart={begin}
        />
      ) : (
        <Button className="mt-4" size="sm" onClick={() => begin()}>
          Try again
        </Button>
      )}
      <div className="mt-5 flex flex-wrap gap-2 border-t border-border pt-4">
        <Button
          variant="ghost"
          size="sm"
          disabled={cancelAuth.isPending || startAuth.isPending || completeAuth.isPending}
          onClick={() => leave(onBack)}
        >
          Back
        </Button>
        <Button
          variant="ghost"
          size="sm"
          disabled={cancelAuth.isPending || startAuth.isPending || completeAuth.isPending}
          onClick={() => leave(onChooseProvider)}
        >
          Choose a different provider
        </Button>
      </div>
    </section>
  );
}

function GoogleWarningSteps() {
  return (
    <div className="mt-3 max-w-md rounded-md border border-border bg-muted/30 px-3 py-2.5 text-xs text-muted-foreground">
      <p className="font-medium text-foreground">
        Google may say it hasn&rsquo;t verified this app
      </p>
      <p className="mt-1">
        Select Advanced, then Go to mxr (unsafe). Allow access to your mail, then select Continue.
      </p>
    </div>
  );
}

function GoogleStart({
  email,
  choice,
  onChoiceChange,
  keys,
  onKeysChange,
  onStart,
}: {
  email: string;
  choice: GoogleKeys;
  onChoiceChange: (choice: GoogleKeys) => void;
  keys: GmailCustomCredentials;
  onKeysChange: (keys: GmailCustomCredentials) => void;
  onStart: (keys?: GmailCustomCredentials) => void;
}) {
  return (
    <>
      <p className="mt-4 max-w-[60ch] text-sm text-muted-foreground">
        mxr will read, send and organize your Gmail so that you can use it here. It keeps your mail
        on your own computer, and the makers of mxr cannot see it. Mail goes to an AI service only
        if you set one up. Read the{" "}
        <ExternalLink href="https://mxr.sh/privacy/">privacy policy</ExternalLink>.
      </p>
      <div className="mt-5 max-w-2xl">
        <ChoiceTiles
          label="How to sign in to Google"
          tiles={GOOGLE_KEY_TILES}
          value={choice}
          onChange={onChoiceChange}
          className="sm:grid-cols-2"
        />
      </div>
      <p className="mt-4 max-w-[60ch] text-sm text-muted-foreground">
        Google opens in your browser. Sign in as {email} and allow access. mxr finishes the rest.
      </p>
      {choice === "mxr" ? (
        <>
          <GoogleWarningSteps />
          <Button className="mt-4" size="sm" onClick={() => onStart()}>
            Sign in with Google
          </Button>
        </>
      ) : (
        <form
          className="mt-4 max-w-md space-y-3"
          onSubmit={(event) => {
            event.preventDefault();
            onStart(keys);
          }}
        >
          <Text
            label="Google client ID"
            required
            autoComplete="off"
            value={keys.clientId}
            onChange={(clientId) => onKeysChange({ ...keys, clientId: clientId.trim() })}
          />
          <Text
            label="Google client secret"
            type="password"
            required
            autoComplete="off"
            value={keys.clientSecret}
            onChange={(clientSecret) =>
              onKeysChange({ ...keys, clientSecret: clientSecret.trim() })
            }
          />
          <Button type="submit" size="sm">
            Sign in with Google
          </Button>
          <details className="rounded-md border border-border px-3 py-2 text-xs">
            <summary className="cursor-pointer text-muted-foreground">
              How to get a client ID and secret
            </summary>
            <ol className="mt-3 list-decimal space-y-1 pl-4 text-muted-foreground">
              <li>
                Open{" "}
                <ExternalLink href={PERSONAL_MODE_URL}>
                  Google&rsquo;s personal app page
                </ExternalLink>
                . Sign in as {email}. No other account can use these keys.
              </li>
              <li>Choose Desktop app, accept the terms, then select Continue.</li>
              <li>Copy the client ID and secret. Google shows the secret only once.</li>
              <li>
                Turn on the <ExternalLink href={GMAIL_API_URL}>Gmail API</ExternalLink> in the same
                project.
              </li>
            </ol>
          </details>
        </form>
      )}
    </>
  );
}
