-- Removing an asks answer that a newer asks policy already replaced changes no
-- view, so it must not mark the thread's history stale.
DROP TRIGGER IF EXISTS conversation_facet_delete;
CREATE TRIGGER conversation_facet_delete AFTER DELETE ON mail_assessments
WHEN NOT (
    OLD.policy_version LIKE 'asks-r2c-%'
    AND EXISTS (
        SELECT 1 FROM mail_assessments newer
        WHERE newer.message_id = OLD.message_id
            AND newer.policy_version LIKE 'asks-r2c-%'
            AND CAST(substr(newer.policy_version, 10) AS INTEGER)
                > CAST(substr(OLD.policy_version, 10) AS INTEGER)
    )
)
BEGIN
    UPDATE conversation_facet_clock SET revision = revision + 1 WHERE id = 1;
    INSERT INTO conversation_view_inputs
    SELECT account_id, thread_id, 1 FROM messages WHERE id = OLD.message_id
        AND EXISTS (SELECT 1 FROM accounts own WHERE own.id = messages.account_id)
    ON CONFLICT(account_id, thread_id) DO UPDATE SET revision = revision + 1;
END;
