CREATE INDEX IF NOT EXISTS idx_messages_unread ON messages(account_id, id, flags) WHERE (flags & 1) = 0;
