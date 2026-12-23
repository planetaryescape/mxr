(() => {
  const banner = document.getElementById("status-banner");
  const qrSection = document.getElementById("qr-section");
  const qrClaimBtn = document.getElementById("qr-claim-btn");
  const passkeySection = document.getElementById("passkey-section");
  const passkeyBtn = document.getElementById("passkey-btn");
  const approvalIdle = document.getElementById("approval-idle");
  const approvalPending = document.getElementById("approval-pending");
  const approvalBtn = document.getElementById("approval-btn");
  const approvalCancelBtn = document.getElementById("approval-cancel-btn");
  const approvalCode = document.getElementById("approval-code");
  const approvalTimer = document.getElementById("approval-timer");
  const codeForm = document.getElementById("code-form");
  const codeInput = document.getElementById("code-input");
  const codeSubmitBtn = document.getElementById("code-submit-btn");

  let activeApproval = null;
  let pollTimer = null;
  let pollAbortController = null;
  let pendingQrTicket = null;

  function showBanner(message, kind) {
    banner.textContent = message;
    banner.className = "banner " + (kind || "");
    banner.hidden = !message;
  }

  function b64urlToBytes(value) {
    const padded = value.replace(/-/g, "+").replace(/_/g, "/") + "=".repeat((4 - (value.length % 4)) % 4);
    const bin = atob(padded);
    const out = new Uint8Array(bin.length);
    for (let i = 0; i < bin.length; i += 1) {
      out[i] = bin.charCodeAt(i);
    }
    return out;
  }

  function bytesToB64url(buffer) {
    const bytes = new Uint8Array(buffer);
    let bin = "";
    for (let i = 0; i < bytes.length; i += 1) {
      bin += String.fromCharCode(bytes[i]);
    }
    return btoa(bin).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/g, "");
  }

  function parseRequestOptions(raw) {
    if (window.PublicKeyCredential && typeof PublicKeyCredential.parseRequestOptionsFromJSON === "function") {
      return PublicKeyCredential.parseRequestOptionsFromJSON(raw);
    }
    const copy = Object.assign({}, raw);
    copy.challenge = b64urlToBytes(raw.challenge);
    if (Array.isArray(raw.allowCredentials)) {
      copy.allowCredentials = raw.allowCredentials.map((cred) =>
        Object.assign({}, cred, { id: b64urlToBytes(cred.id) })
      );
    }
    return copy;
  }

  function serializeAssertion(credential) {
    if (typeof credential.toJSON === "function") {
      return credential.toJSON();
    }
    const resp = credential.response;
    return {
      id: credential.id,
      rawId: bytesToB64url(credential.rawId),
      type: credential.type,
      authenticatorAttachment: credential.authenticatorAttachment || undefined,
      clientExtensionResults: credential.getClientExtensionResults ? credential.getClientExtensionResults() : {},
      response: {
        authenticatorData: bytesToB64url(resp.authenticatorData),
        clientDataJSON: bytesToB64url(resp.clientDataJSON),
        signature: bytesToB64url(resp.signature),
        userHandle: resp.userHandle ? bytesToB64url(resp.userHandle) : null,
      },
    };
  }

  async function signInWithPasskey() {
    showBanner("", "");
    passkeyBtn.disabled = true;
    try {
      const startRes = await fetch("/api/v1/remote/auth/passkey/start", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: "{}",
      });
      const startData = await startRes.json();
      if (!startRes.ok) {
        showBanner(startData.message || "Could not start passkey sign-in.", "error");
        return;
      }
      const publicKey = parseRequestOptions(startData.options);
      let credential;
      try {
        credential = await navigator.credentials.get({ publicKey });
      } catch (err) {
        if (err && (err.name === "NotAllowedError" || err.name === "AbortError")) {
          showBanner("Passkey prompt cancelled.", "");
          return;
        }
        showBanner("Passkey sign-in failed in this browser.", "error");
        return;
      }
      const encoded = serializeAssertion(credential);
      const finishRes = await fetch("/api/v1/remote/auth/passkey/finish", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
          ceremony_id: startData.ceremony_id,
          credential: encoded,
        }),
      });
      if (finishRes.ok) {
        showBanner("Signed in. Opening your mailbox...", "ok");
        window.location.replace("/");
        return;
      }
      const errData = await finishRes.json().catch(() => ({}));
      if (
        finishRes.status === 404 &&
        window.PublicKeyCredential &&
        typeof PublicKeyCredential.signalUnknownCredential === "function" &&
        publicKey.rpId
      ) {
        try {
          await PublicKeyCredential.signalUnknownCredential({
            rpId: publicKey.rpId,
            credentialId: encoded.id,
          });
        } catch (signalErr) {
          console.warn("signalUnknownCredential warning:", signalErr);
        }
      }
      showBanner(errData.message || "Passkey verification failed.", "error");
    } catch {
      showBanner("Network error during passkey sign-in.", "error");
    } finally {
      passkeyBtn.disabled = false;
    }
  }

  function stopApprovalPolling() {
    if (pollTimer) {
      clearInterval(pollTimer);
      pollTimer = null;
    }
    if (pollAbortController) {
      pollAbortController.abort();
      pollAbortController = null;
    }
    activeApproval = null;
    approvalPending.hidden = true;
    approvalIdle.hidden = false;
  }

  function cancelDeviceApproval() {
    const pending = activeApproval;
    stopApprovalPolling();
    if (!pending) return;
    fetch("/api/v1/remote/auth/approval/cancel", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({
        request_id: pending.request_id,
        claim_secret: pending.claim_secret,
      }),
      keepalive: true,
    }).catch(() => {});
  }

  async function startDeviceApproval() {
    showBanner("", "");
    approvalBtn.disabled = true;
    try {
      const res = await fetch("/api/v1/remote/auth/approval/start", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: "{}",
      });
      const data = await res.json();
      if (!res.ok) {
        showBanner(data.message || "Could not start device approval.", "error");
        return;
      }
      activeApproval = data;
      approvalCode.textContent = data.code;
      approvalIdle.hidden = true;
      approvalPending.hidden = false;
      updateApprovalTimer();
      pollTimer = setInterval(pollDeviceApproval, 2000);
    } catch {
      showBanner("Network error while requesting approval.", "error");
    } finally {
      approvalBtn.disabled = false;
    }
  }

  function updateApprovalTimer() {
    if (!activeApproval) return;
    const remaining = Math.max(0, Math.floor(activeApproval.expires_at - Date.now() / 1000));
    const mins = Math.floor(remaining / 60);
    const secs = String(remaining % 60).padStart(2, "0");
    approvalTimer.textContent = "Waiting for approval (" + mins + ":" + secs + " left)";
    if (remaining === 0) {
      stopApprovalPolling();
      showBanner("Approval request expired. Start a new one to try again.", "error");
    }
  }

  async function pollDeviceApproval() {
    if (!activeApproval) return;
    updateApprovalTimer();
    const current = activeApproval;
    if (!current) return;
    if (pollAbortController) {
      pollAbortController.abort();
    }
    const controller = new AbortController();
    pollAbortController = controller;
    try {
      const res = await fetch("/api/v1/remote/auth/approval/poll", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
          request_id: current.request_id,
          claim_secret: current.claim_secret,
        }),
        signal: controller.signal,
      });
      if (!activeApproval || activeApproval.request_id !== current.request_id) {
        return;
      }
      const data = await res.json().catch(() => ({}));
      if (!activeApproval || activeApproval.request_id !== current.request_id) {
        return;
      }
      if (res.ok && data.status === "approved") {
        stopApprovalPolling();
        showBanner("Approved. Opening your mailbox...", "ok");
        window.location.replace("/");
      } else if (data.status === "expired" || res.status === 401) {
        stopApprovalPolling();
        showBanner("Approval request expired or was rejected.", "error");
      }
    } catch {
    } finally {
      if (pollAbortController === controller) {
        pollAbortController = null;
      }
    }
  }

  async function claimQrTicket() {
    if (!pendingQrTicket) return;
    showBanner("", "");
    qrClaimBtn.disabled = true;
    try {
      const res = await fetch("/api/v1/remote/auth/qr/claim", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ ticket: pendingQrTicket }),
      });
      if (res.ok) {
        pendingQrTicket = null;
        showBanner("Signed in. Opening your mailbox...", "ok");
        window.location.replace("/");
        return;
      }
      const errData = await res.json().catch(() => ({}));
      if (res.status === 400 || res.status === 401 || res.status === 404) {
        pendingQrTicket = null;
        qrSection.hidden = true;
      }
      showBanner(errData.message || "This sign-in link expired or was already used.", "error");
    } catch {
      showBanner("Network error while signing in.", "error");
    } finally {
      qrClaimBtn.disabled = false;
    }
  }

  async function submitCliCode(event) {
    event.preventDefault();
    showBanner("", "");
    const code = codeInput.value.trim();
    if (code.length < 64) {
      showBanner("Paste your host access key or full 64-character code from mxr web.", "error");
      return;
    }
    codeSubmitBtn.disabled = true;
    try {
      const body = new URLSearchParams();
      body.set("code", code);
      const res = await fetch("/api/v1/remote/browser-session", {
        method: "POST",
        headers: {
          "Content-Type": "application/x-www-form-urlencoded",
          Accept: "application/json",
        },
        body: body.toString(),
      });
      if (res.ok || res.redirected) {
        showBanner("Connected. Opening your mailbox...", "ok");
        window.location.replace("/");
        return;
      }
      const errData = await res.json().catch(() => ({}));
      showBanner(
        errData.message || "That key or code is invalid or expired. Check it and try again.",
        "error",
      );
    } catch {
      showBanner("Network error while submitting connection code.", "error");
    } finally {
      codeSubmitBtn.disabled = false;
    }
  }

  async function init() {
    const hash = window.location.hash || "";
    if (hash.startsWith("#mxr-ticket=")) {
      let rawTicket = "";
      try {
        rawTicket = decodeURIComponent(hash.slice("#mxr-ticket=".length)).trim();
      } catch {
        rawTicket = "";
      }
      window.history.replaceState(null, "", window.location.pathname || "/");
      if (/^[0-9a-f]{64}$/i.test(rawTicket)) {
        pendingQrTicket = rawTicket.toLowerCase();
        qrSection.hidden = false;
      } else {
        showBanner("Invalid sign-in link.", "error");
      }
    }

    if (window.PublicKeyCredential) {
      try {
        const res = await fetch("/api/v1/remote/auth/status");
        if (res.ok) {
          const data = await res.json();
          if (data.has_passkeys) {
            passkeySection.hidden = false;
          }
        }
      } catch {
      }
    }
  }

  passkeyBtn.addEventListener("click", signInWithPasskey);
  approvalBtn.addEventListener("click", startDeviceApproval);
  approvalCancelBtn.addEventListener("click", cancelDeviceApproval);
  qrClaimBtn.addEventListener("click", claimQrTicket);
  codeForm.addEventListener("submit", submitCliCode);

  init();
})();
