CREATE TABLE IF NOT EXISTS pending_provider_draft_deletions (
    id TEXT PRIMARY KEY,
    account_id TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    provider_draft_id TEXT NOT NULL,
    message_id_header TEXT,
    reason TEXT NOT NULL,
    last_error TEXT,
    attempts INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_pending_provider_draft_deletions_account
    ON pending_provider_draft_deletions (account_id, updated_at);

UPDATE drafts
SET sync_state = 'syncing',
    synced_local_revision = NULL
WHERE provider_draft_id IS NOT NULL
  AND sync_state = 'local_only';
