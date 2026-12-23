UPDATE deliveries SET stage_event_at = last_event_at WHERE stage_event_at IS NULL;
UPDATE deliveries
SET eta_event_at = last_event_at
WHERE eta_event_at IS NULL AND (eta_from IS NOT NULL OR eta_until IS NOT NULL);

CREATE TABLE IF NOT EXISTS delivery_dismissals (
    id TEXT PRIMARY KEY,
    account_id TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    delivery_id TEXT REFERENCES deliveries(id) ON DELETE CASCADE,
    sender_email TEXT NOT NULL,
    sender_domain TEXT NOT NULL,
    subject_template TEXT NOT NULL,
    shape_bits INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_delivery_dismissals_account_sender
    ON delivery_dismissals(account_id, lower(sender_email));
CREATE INDEX IF NOT EXISTS idx_delivery_dismissals_delivery
    ON delivery_dismissals(delivery_id);

CREATE TRIGGER IF NOT EXISTS assessment_input_deliveries_dismiss_update AFTER UPDATE ON deliveries
WHEN OLD.dismissed_at IS NOT NEW.dismissed_at
BEGIN
    UPDATE assessment_inputs SET revision = revision + 1 WHERE id = 1;
    INSERT INTO assessment_thread_inputs(account_id, thread_id, revision, dirty)
    SELECT DISTINCT m.account_id, m.thread_id, (SELECT revision FROM assessment_inputs WHERE id = 1), 1
    FROM delivery_messages dm
    JOIN messages m ON m.id = dm.message_id
    WHERE dm.delivery_id = NEW.id
      AND EXISTS (SELECT 1 FROM accounts own WHERE own.id = m.account_id)
    ON CONFLICT(account_id, thread_id) DO UPDATE SET revision = excluded.revision, dirty = 1;
END;
