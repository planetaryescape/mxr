CREATE TABLE IF NOT EXISTS message_provider_locations (
    account_id      TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    provider_id     TEXT NOT NULL,
    message_id      TEXT NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
    label_ids_json  TEXT NOT NULL DEFAULT '[]',
    updated_at      INTEGER NOT NULL DEFAULT (CAST(strftime('%s', 'now') AS INTEGER)),
    PRIMARY KEY (account_id, provider_id)
);

CREATE INDEX IF NOT EXISTS idx_message_provider_locations_message
    ON message_provider_locations(message_id);

CREATE TABLE IF NOT EXISTS message_identity_aliases (
    account_id  TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    alias_id    TEXT NOT NULL,
    message_id  TEXT NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
    PRIMARY KEY (account_id, alias_id)
);

CREATE INDEX IF NOT EXISTS idx_message_identity_aliases_message
    ON message_identity_aliases(message_id);

CREATE INDEX IF NOT EXISTS idx_messages_account_in_reply_to_norm
    ON messages(account_id, in_reply_to_norm)
    WHERE in_reply_to_norm IS NOT NULL;

CREATE INDEX IF NOT EXISTS idx_messages_account_references_only
    ON messages(account_id, id, reference_headers)
    WHERE in_reply_to_norm IS NULL
      AND reference_headers IS NOT NULL
      AND reference_headers != '[]';

INSERT OR IGNORE INTO message_provider_locations (
    account_id,
    provider_id,
    message_id,
    label_ids_json,
    updated_at
)
SELECT
    m.account_id,
    m.provider_id,
    m.id,
    COALESCE(
        (SELECT json_group_array(ml.label_id)
         FROM message_labels ml
         WHERE ml.message_id = m.id),
        '[]'
    ),
    COALESCE(m.stored_at, CAST(strftime('%s', 'now') AS INTEGER))
FROM messages m;

INSERT OR IGNORE INTO search_reindex_pending (message_id, marked_at)
SELECT m.id, CAST(strftime('%s', 'now') AS INTEGER)
FROM messages m
WHERE (m.flags & 128) = 0
  AND (
      EXISTS (
          SELECT 1
          FROM reply_pairs p
          JOIN messages r ON r.id = p.reply_message_id
          WHERE p.parent_message_id = m.id
            AND p.direction = 'i_replied'
            AND (r.flags & 4) = 0
      )
      OR (
          m.message_id_header_norm IS NOT NULL
          AND EXISTS (
              SELECT 1
              FROM messages r
              WHERE r.account_id = m.account_id
                AND r.in_reply_to_norm = m.message_id_header_norm
                AND r.id != m.id
                AND (r.direction = 'outbound' OR (r.flags & 8) != 0)
                AND (r.flags & 4) = 0
          )
      )
      OR (
          (m.flags & 8) = 0
          AND (m.flags & 4) = 0
          AND m.direction != 'outbound'
          AND EXISTS (
              SELECT 1
              FROM accounts a
              WHERE a.id = m.account_id
                AND LOWER(COALESCE(a.sync_provider, '')) IN ('"gmail"', '"outlookpersonal"', '"outlookwork"')
          )
          AND EXISTS (
              SELECT 1
              FROM messages r
              WHERE r.account_id = m.account_id
                AND r.thread_id = m.thread_id
                AND r.id != m.id
                AND r.date >= m.date
                AND r.in_reply_to_norm IS NULL
                AND (r.reference_headers IS NULL OR r.reference_headers = '[]')
                AND (r.direction = 'outbound' OR (r.flags & 8) != 0)
                AND (r.flags & 4) = 0
          )
      )
  );

UPDATE messages
SET flags = flags | 128
WHERE (flags & 128) = 0
  AND (
      EXISTS (
          SELECT 1
          FROM reply_pairs p
          JOIN messages r ON r.id = p.reply_message_id
          WHERE p.parent_message_id = messages.id
            AND p.direction = 'i_replied'
            AND (r.flags & 4) = 0
      )
      OR (
          messages.message_id_header_norm IS NOT NULL
          AND EXISTS (
              SELECT 1
              FROM messages r
              WHERE r.account_id = messages.account_id
                AND r.in_reply_to_norm = messages.message_id_header_norm
                AND r.id != messages.id
                AND (r.direction = 'outbound' OR (r.flags & 8) != 0)
                AND (r.flags & 4) = 0
          )
      )
      OR (
          (messages.flags & 8) = 0
          AND (messages.flags & 4) = 0
          AND messages.direction != 'outbound'
          AND EXISTS (
              SELECT 1
              FROM accounts a
              WHERE a.id = messages.account_id
                AND LOWER(COALESCE(a.sync_provider, '')) IN ('"gmail"', '"outlookpersonal"', '"outlookwork"')
          )
          AND EXISTS (
              SELECT 1
              FROM messages r
              WHERE r.account_id = messages.account_id
                AND r.thread_id = messages.thread_id
                AND r.id != messages.id
                AND r.date >= messages.date
                AND r.in_reply_to_norm IS NULL
                AND (r.reference_headers IS NULL OR r.reference_headers = '[]')
                AND (r.direction = 'outbound' OR (r.flags & 8) != 0)
                AND (r.flags & 4) = 0
          )
      )
  );
