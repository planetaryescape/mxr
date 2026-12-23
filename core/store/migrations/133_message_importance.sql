CREATE TABLE IF NOT EXISTS message_importance (
    message_id TEXT PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE,
    account_id TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    thread_id TEXT NOT NULL,
    policy_version TEXT NOT NULL,
    input_fingerprint TEXT NOT NULL,
    level TEXT NOT NULL CHECK(level IN ('urgent', 'important', 'normal', 'low')),
    breakthrough INTEGER NOT NULL CHECK(breakthrough IN (0, 1)),
    reason TEXT NOT NULL,
    source TEXT NOT NULL,
    model TEXT,
    dismissed_at INTEGER,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_message_importance_breakthrough
    ON message_importance(account_id, breakthrough, dismissed_at, updated_at DESC);

CREATE INDEX IF NOT EXISTS idx_message_importance_thread
    ON message_importance(account_id, thread_id);
