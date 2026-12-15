ALTER TABLE mode_corrections ADD COLUMN profile_json TEXT;

CREATE INDEX IF NOT EXISTS idx_mode_corrections_learned
ON mode_corrections(account_id, sender_email)
WHERE scope = 'email' AND undone_at IS NULL AND profile_json IS NOT NULL;

DROP TRIGGER IF EXISTS assessment_input_mode_corrections_insert;
DROP TRIGGER IF EXISTS assessment_input_mode_corrections_update;

CREATE TRIGGER assessment_input_mode_corrections_insert AFTER INSERT ON mode_corrections
WHEN NEW.scope = 'email' AND NEW.profile_json IS NOT NULL AND NEW.undone_at IS NULL
BEGIN
    UPDATE assessment_inputs SET revision = revision + 1 WHERE id = 1;
    INSERT INTO assessment_thread_inputs(account_id, thread_id, revision, dirty)
    SELECT DISTINCT m.account_id, m.thread_id, (SELECT revision FROM assessment_inputs WHERE id = 1), 1
    FROM messages m
    WHERE m.account_id = NEW.account_id AND (
        lower(m.from_email) = lower(NEW.sender_email)
        OR (
            json_extract(NEW.profile_json, '$.list_id') IS NOT NULL
            AND m.list_id IS NOT NULL
            AND (
                lower(m.list_id) = json_extract(NEW.profile_json, '$.list_id')
                OR instr(lower(m.list_id), '<' || json_extract(NEW.profile_json, '$.list_id') || '>') > 0
            )
        )
    )
    ON CONFLICT(account_id, thread_id) DO UPDATE SET revision = excluded.revision, dirty = 1;
END;

CREATE TRIGGER assessment_input_mode_corrections_update AFTER UPDATE ON mode_corrections
WHEN OLD.undone_at IS NOT NEW.undone_at AND NEW.scope = 'email' AND NEW.profile_json IS NOT NULL
BEGIN
    UPDATE assessment_inputs SET revision = revision + 1 WHERE id = 1;
    INSERT INTO assessment_thread_inputs(account_id, thread_id, revision, dirty)
    SELECT DISTINCT m.account_id, m.thread_id, (SELECT revision FROM assessment_inputs WHERE id = 1), 1
    FROM messages m
    WHERE m.account_id = NEW.account_id AND (
        lower(m.from_email) = lower(NEW.sender_email)
        OR (
            json_extract(NEW.profile_json, '$.list_id') IS NOT NULL
            AND m.list_id IS NOT NULL
            AND (
                lower(m.list_id) = json_extract(NEW.profile_json, '$.list_id')
                OR instr(lower(m.list_id), '<' || json_extract(NEW.profile_json, '$.list_id') || '>') > 0
            )
        )
    )
    ON CONFLICT(account_id, thread_id) DO UPDATE SET revision = excluded.revision, dirty = 1;
END;
