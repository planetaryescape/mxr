DROP INDEX IF EXISTS idx_assessment_sender;
CREATE INDEX IF NOT EXISTS idx_assessment_sender ON messages(account_id, lower(from_email), thread_id);
DROP INDEX IF EXISTS idx_assessment_thread_senders;
CREATE INDEX IF NOT EXISTS idx_assessment_thread_senders ON messages(account_id, thread_id, lower(from_email));
DROP VIEW IF EXISTS assessment_effective_thread_inputs;
CREATE VIEW IF NOT EXISTS assessment_effective_thread_inputs AS
SELECT i.*, max(i.revision, COALESCE((
    SELECT max(s.revision) FROM messages m JOIN assessment_sender_inputs s
      ON s.account_id = m.account_id AND s.email = lower(m.from_email)
    WHERE m.account_id = i.account_id AND m.thread_id = i.thread_id
), -1)) AS effective_revision
FROM assessment_thread_inputs i;
DROP TRIGGER IF EXISTS assessment_input_screener_decisions_insert;
CREATE TRIGGER IF NOT EXISTS assessment_input_screener_decisions_insert AFTER INSERT ON screener_decisions

BEGIN
    UPDATE assessment_inputs SET revision = revision + 1 WHERE id = 1;
    INSERT INTO assessment_thread_inputs(account_id, thread_id, revision, dirty)
    SELECT account_id, thread_id, (SELECT revision FROM assessment_inputs WHERE id = 1), 1 FROM (SELECT account_id, thread_id FROM messages WHERE account_id = NEW.account_id) affected WHERE EXISTS (SELECT 1 FROM accounts own WHERE own.id = affected.account_id)
    ON CONFLICT(account_id, thread_id) DO UPDATE SET revision = excluded.revision, dirty = 1;
END;
DROP TRIGGER IF EXISTS assessment_input_screener_decisions_update;
CREATE TRIGGER IF NOT EXISTS assessment_input_screener_decisions_update AFTER UPDATE ON screener_decisions
WHEN OLD.account_id IS NOT NEW.account_id OR OLD.sender_email IS NOT NEW.sender_email OR OLD.disposition IS NOT NEW.disposition OR OLD.decided_at IS NOT NEW.decided_at
BEGIN
    UPDATE assessment_inputs SET revision = revision + 1 WHERE id = 1;
    INSERT INTO assessment_thread_inputs(account_id, thread_id, revision, dirty)
    SELECT account_id, thread_id, (SELECT revision FROM assessment_inputs WHERE id = 1), 1 FROM (SELECT account_id, thread_id FROM messages WHERE account_id = OLD.account_id UNION SELECT account_id, thread_id FROM messages WHERE account_id = NEW.account_id) affected WHERE EXISTS (SELECT 1 FROM accounts own WHERE own.id = affected.account_id)
    ON CONFLICT(account_id, thread_id) DO UPDATE SET revision = excluded.revision, dirty = 1;
END;
DROP TRIGGER IF EXISTS assessment_input_screener_decisions_delete;
CREATE TRIGGER IF NOT EXISTS assessment_input_screener_decisions_delete AFTER DELETE ON screener_decisions

BEGIN
    UPDATE assessment_inputs SET revision = revision + 1 WHERE id = 1;
    INSERT INTO assessment_thread_inputs(account_id, thread_id, revision, dirty)
    SELECT account_id, thread_id, (SELECT revision FROM assessment_inputs WHERE id = 1), 1 FROM (SELECT account_id, thread_id FROM messages WHERE account_id = OLD.account_id) affected WHERE EXISTS (SELECT 1 FROM accounts own WHERE own.id = affected.account_id)
    ON CONFLICT(account_id, thread_id) DO UPDATE SET revision = excluded.revision, dirty = 1;
END;
