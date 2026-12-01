DROP INDEX IF EXISTS idx_assessment_sender;
CREATE INDEX idx_assessment_sender ON messages(account_id, lower(from_email), thread_id, direction);
DROP INDEX IF EXISTS idx_assessment_thread_senders;
CREATE INDEX idx_assessment_thread_senders ON messages(account_id, thread_id, lower(from_email), direction);
DROP VIEW IF EXISTS assessment_effective_thread_inputs;
CREATE VIEW assessment_effective_thread_inputs AS
SELECT i.*, max(i.revision, COALESCE((
    SELECT max(s.revision) FROM messages m JOIN assessment_sender_inputs s
      ON s.account_id = m.account_id AND s.email = lower(m.from_email)
    WHERE m.account_id = i.account_id AND m.thread_id = i.thread_id AND m.direction != 'outbound'
), -1)) AS effective_revision
FROM assessment_thread_inputs i;
DROP TRIGGER IF EXISTS assessment_input_screener_decisions_insert;
DROP TRIGGER IF EXISTS assessment_input_screener_decisions_update;
DROP TRIGGER IF EXISTS assessment_input_screener_decisions_delete;
CREATE TRIGGER assessment_input_screener_decisions_insert AFTER INSERT ON screener_decisions
BEGIN
    UPDATE assessment_inputs SET revision = revision + 1 WHERE id = 1;
    INSERT INTO assessment_thread_inputs(account_id, thread_id, revision, dirty)
    SELECT DISTINCT m.account_id, m.thread_id, (SELECT revision FROM assessment_inputs WHERE id = 1), 1
    FROM messages m
    WHERE (m.account_id = NEW.account_id AND (
        lower(m.from_email) = lower(NEW.sender_email)
        OR EXISTS (SELECT 1 FROM json_each(m.to_addrs) WHERE lower(json_extract(value, '$.email')) = lower(NEW.sender_email))
        OR EXISTS (SELECT 1 FROM json_each(m.cc_addrs) WHERE lower(json_extract(value, '$.email')) = lower(NEW.sender_email))
        OR EXISTS (SELECT 1 FROM json_each(m.bcc_addrs) WHERE lower(json_extract(value, '$.email')) = lower(NEW.sender_email))
    ))
    ON CONFLICT(account_id, thread_id) DO UPDATE SET revision = excluded.revision, dirty = 1;
END;
CREATE TRIGGER assessment_input_screener_decisions_update AFTER UPDATE ON screener_decisions
WHEN OLD.account_id IS NOT NEW.account_id OR OLD.sender_email IS NOT NEW.sender_email OR OLD.disposition IS NOT NEW.disposition OR OLD.decided_at IS NOT NEW.decided_at
BEGIN
    UPDATE assessment_inputs SET revision = revision + 1 WHERE id = 1;
    INSERT INTO assessment_thread_inputs(account_id, thread_id, revision, dirty)
    SELECT DISTINCT m.account_id, m.thread_id, (SELECT revision FROM assessment_inputs WHERE id = 1), 1
    FROM messages m
    WHERE (m.account_id = OLD.account_id AND (
        lower(m.from_email) = lower(OLD.sender_email)
        OR EXISTS (SELECT 1 FROM json_each(m.to_addrs) WHERE lower(json_extract(value, '$.email')) = lower(OLD.sender_email))
        OR EXISTS (SELECT 1 FROM json_each(m.cc_addrs) WHERE lower(json_extract(value, '$.email')) = lower(OLD.sender_email))
        OR EXISTS (SELECT 1 FROM json_each(m.bcc_addrs) WHERE lower(json_extract(value, '$.email')) = lower(OLD.sender_email))
    )) OR (m.account_id = NEW.account_id AND (
        lower(m.from_email) = lower(NEW.sender_email)
        OR EXISTS (SELECT 1 FROM json_each(m.to_addrs) WHERE lower(json_extract(value, '$.email')) = lower(NEW.sender_email))
        OR EXISTS (SELECT 1 FROM json_each(m.cc_addrs) WHERE lower(json_extract(value, '$.email')) = lower(NEW.sender_email))
        OR EXISTS (SELECT 1 FROM json_each(m.bcc_addrs) WHERE lower(json_extract(value, '$.email')) = lower(NEW.sender_email))
    ))
    ON CONFLICT(account_id, thread_id) DO UPDATE SET revision = excluded.revision, dirty = 1;
END;
CREATE TRIGGER assessment_input_screener_decisions_delete AFTER DELETE ON screener_decisions
BEGIN
    UPDATE assessment_inputs SET revision = revision + 1 WHERE id = 1;
    INSERT INTO assessment_thread_inputs(account_id, thread_id, revision, dirty)
    SELECT DISTINCT m.account_id, m.thread_id, (SELECT revision FROM assessment_inputs WHERE id = 1), 1
    FROM messages m
    WHERE (m.account_id = OLD.account_id AND (
        lower(m.from_email) = lower(OLD.sender_email)
        OR EXISTS (SELECT 1 FROM json_each(m.to_addrs) WHERE lower(json_extract(value, '$.email')) = lower(OLD.sender_email))
        OR EXISTS (SELECT 1 FROM json_each(m.cc_addrs) WHERE lower(json_extract(value, '$.email')) = lower(OLD.sender_email))
        OR EXISTS (SELECT 1 FROM json_each(m.bcc_addrs) WHERE lower(json_extract(value, '$.email')) = lower(OLD.sender_email))
    ))
    ON CONFLICT(account_id, thread_id) DO UPDATE SET revision = excluded.revision, dirty = 1;
END;
