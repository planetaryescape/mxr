CREATE TABLE IF NOT EXISTS remote_passkeys (
    credential_id TEXT PRIMARY KEY,
    user_id TEXT NOT NULL,
    name TEXT NOT NULL,
    aaguid TEXT NOT NULL,
    device_type TEXT NOT NULL,
    backed_up INTEGER NOT NULL DEFAULT 0 CHECK(backed_up IN (0, 1)),
    transports_json TEXT NOT NULL DEFAULT '[]',
    passkey_json TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    last_used_at INTEGER
);

CREATE TABLE IF NOT EXISTS remote_passkey_sessions (
    session_id TEXT PRIMARY KEY,
    mail_verifier TEXT NOT NULL,
    passkey_id TEXT REFERENCES remote_passkeys(credential_id) ON DELETE CASCADE,
    label TEXT NOT NULL DEFAULT 'Browser',
    created_at INTEGER NOT NULL,
    expires_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS remote_passkey_sessions_passkey ON remote_passkey_sessions(passkey_id);

CREATE TABLE IF NOT EXISTS remote_browser_approvals (
    request_id TEXT PRIMARY KEY,
    code TEXT NOT NULL,
    device_name TEXT NOT NULL,
    claim_verifier TEXT NOT NULL,
    approved INTEGER NOT NULL DEFAULT 0 CHECK(approved IN (0, 1)),
    approved_by TEXT,
    expires_at INTEGER NOT NULL,
    created_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS remote_qr_tickets (
    ticket_verifier TEXT PRIMARY KEY,
    created_by TEXT NOT NULL,
    expires_at INTEGER NOT NULL
);
