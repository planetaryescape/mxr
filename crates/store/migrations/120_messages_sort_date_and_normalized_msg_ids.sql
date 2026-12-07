DROP TRIGGER IF EXISTS messages_au;
CREATE TRIGGER messages_au AFTER UPDATE OF subject, from_email, from_name, snippet ON messages
WHEN OLD.subject IS NOT NEW.subject
  OR OLD.from_email IS NOT NEW.from_email
  OR OLD.from_name IS NOT NEW.from_name
  OR OLD.snippet IS NOT NEW.snippet
BEGIN
    INSERT INTO messages_fts(messages_fts, rowid, subject, from_email, from_name, snippet)
    VALUES ('delete', old.rowid, old.subject, old.from_email, old.from_name, old.snippet);
    INSERT INTO messages_fts(rowid, subject, from_email, from_name, snippet)
    VALUES (new.rowid, new.subject, new.from_email, new.from_name, new.snippet);
END;

UPDATE messages
SET
    sort_date = CASE
        WHEN date > CAST(strftime('%s', 'now') AS INTEGER) + 86400 THEN 0
        ELSE date
    END,
    message_id_header_norm = NULLIF(
        lower(trim(rtrim(ltrim(trim(message_id_header, ' ' || char(9) || char(10) || char(13)), '<'), '>'), ' ' || char(9) || char(10) || char(13))),
        ''
    ),
    in_reply_to_norm = NULLIF(
        lower(trim(rtrim(ltrim(trim(in_reply_to, ' ' || char(9) || char(10) || char(13)), '<'), '>'), ' ' || char(9) || char(10) || char(13))),
        ''
    );

CREATE INDEX IF NOT EXISTS idx_messages_account_sort_date
    ON messages(account_id, sort_date DESC, id DESC);
CREATE INDEX IF NOT EXISTS idx_messages_sort_date
    ON messages(sort_date DESC, id DESC);
CREATE INDEX IF NOT EXISTS idx_messages_thread_sort_date
    ON messages(thread_id, sort_date ASC, id ASC);
CREATE INDEX IF NOT EXISTS idx_messages_date_id
    ON messages(date DESC, id DESC);
CREATE INDEX IF NOT EXISTS idx_messages_account_msgidhdr_norm
    ON messages(account_id, message_id_header_norm);
DROP INDEX IF EXISTS idx_messages_sender_history;
CREATE INDEX idx_messages_sender_history
    ON messages(account_id, lower(from_email), date DESC, id DESC, thread_id);

CREATE TRIGGER IF NOT EXISTS messages_derived_columns_insert
AFTER INSERT ON messages
WHEN (NEW.sort_date = 0 AND NEW.date != 0 AND NEW.date <= CAST(strftime('%s', 'now') AS INTEGER) + 86400)
  OR (NEW.message_id_header IS NOT NULL AND NEW.message_id_header_norm IS NULL
      AND trim(rtrim(ltrim(trim(NEW.message_id_header, ' ' || char(9) || char(10) || char(13)), '<'), '>'), ' ' || char(9) || char(10) || char(13)) != '')
  OR (NEW.in_reply_to IS NOT NULL AND NEW.in_reply_to_norm IS NULL
      AND trim(rtrim(ltrim(trim(NEW.in_reply_to, ' ' || char(9) || char(10) || char(13)), '<'), '>'), ' ' || char(9) || char(10) || char(13)) != '')
BEGIN
    UPDATE messages
    SET
        sort_date = CASE
            WHEN NEW.sort_date = 0 AND NEW.date != 0 AND NEW.date <= CAST(strftime('%s', 'now') AS INTEGER) + 86400 THEN NEW.date
            ELSE NEW.sort_date
        END,
        message_id_header_norm = CASE
            WHEN NEW.message_id_header IS NOT NULL AND NEW.message_id_header_norm IS NULL
            THEN NULLIF(lower(trim(rtrim(ltrim(trim(NEW.message_id_header, ' ' || char(9) || char(10) || char(13)), '<'), '>'), ' ' || char(9) || char(10) || char(13))), '')
            ELSE NEW.message_id_header_norm
        END,
        in_reply_to_norm = CASE
            WHEN NEW.in_reply_to IS NOT NULL AND NEW.in_reply_to_norm IS NULL
            THEN NULLIF(lower(trim(rtrim(ltrim(trim(NEW.in_reply_to, ' ' || char(9) || char(10) || char(13)), '<'), '>'), ' ' || char(9) || char(10) || char(13))), '')
            ELSE NEW.in_reply_to_norm
        END
    WHERE id = NEW.id;
END;

CREATE TRIGGER IF NOT EXISTS messages_derived_columns_update
AFTER UPDATE OF date, message_id_header, in_reply_to ON messages
WHEN (OLD.date IS NOT NEW.date AND OLD.sort_date IS NEW.sort_date
      AND NEW.sort_date != CASE WHEN NEW.date > CAST(strftime('%s', 'now') AS INTEGER) + 86400 THEN 0 ELSE NEW.date END)
  OR (OLD.message_id_header IS NOT NEW.message_id_header AND OLD.message_id_header_norm IS NEW.message_id_header_norm
      AND NEW.message_id_header_norm IS NOT NULLIF(lower(trim(rtrim(ltrim(trim(NEW.message_id_header, ' ' || char(9) || char(10) || char(13)), '<'), '>'), ' ' || char(9) || char(10) || char(13))), ''))
  OR (OLD.in_reply_to IS NOT NEW.in_reply_to AND OLD.in_reply_to_norm IS NEW.in_reply_to_norm
      AND NEW.in_reply_to_norm IS NOT NULLIF(lower(trim(rtrim(ltrim(trim(NEW.in_reply_to, ' ' || char(9) || char(10) || char(13)), '<'), '>'), ' ' || char(9) || char(10) || char(13))), ''))
BEGIN
    UPDATE messages
    SET
        sort_date = CASE
            WHEN NEW.date > CAST(strftime('%s', 'now') AS INTEGER) + 86400 THEN 0
            ELSE NEW.date
        END,
        message_id_header_norm = NULLIF(
            lower(trim(rtrim(ltrim(trim(NEW.message_id_header, ' ' || char(9) || char(10) || char(13)), '<'), '>'), ' ' || char(9) || char(10) || char(13))),
            ''
        ),
        in_reply_to_norm = NULLIF(
            lower(trim(rtrim(ltrim(trim(NEW.in_reply_to, ' ' || char(9) || char(10) || char(13)), '<'), '>'), ' ' || char(9) || char(10) || char(13))),
            ''
        )
    WHERE id = NEW.id;
END;
