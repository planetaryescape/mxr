DROP TRIGGER IF EXISTS thread_role_pages_message_flags;

CREATE TRIGGER IF NOT EXISTS thread_role_pages_message_flags
AFTER UPDATE OF flags ON messages
WHEN (OLD.flags & 2) != (NEW.flags & 2)
BEGIN
    INSERT INTO thread_role_pages (role, account_id, thread_id, latest_date)
    SELECT 'starred', NEW.account_id, NEW.thread_id, CASE WHEN NEW.date > CAST(strftime('%s', 'now') AS INTEGER) + 86400 THEN 0 ELSE NEW.date END
     WHERE (NEW.flags & 2) != 0
    ON CONFLICT(role, account_id, thread_id)
    DO UPDATE SET latest_date = MAX(latest_date, excluded.latest_date);

    DELETE FROM thread_role_pages
     WHERE role = 'starred'
       AND account_id = NEW.account_id
       AND thread_id = NEW.thread_id
       AND (NEW.flags & 2) = 0;

    INSERT INTO thread_role_pages (role, account_id, thread_id, latest_date)
    SELECT 'starred', m.account_id, m.thread_id,
           MAX(CASE WHEN m.date > CAST(strftime('%s', 'now') AS INTEGER) + 86400 THEN 0 ELSE m.date END)
      FROM messages m
     WHERE m.account_id = NEW.account_id
       AND m.thread_id = NEW.thread_id
       AND (m.flags & 2) != 0
     GROUP BY m.account_id, m.thread_id
    ON CONFLICT(role, account_id, thread_id)
    DO UPDATE SET latest_date = MAX(latest_date, excluded.latest_date);
END;

INSERT INTO thread_role_pages (role, account_id, thread_id, latest_date)
SELECT 'all_mail', m.account_id, m.thread_id, MAX(m.sort_date)
  FROM messages m
 GROUP BY m.account_id, m.thread_id
ON CONFLICT(role, account_id, thread_id) DO UPDATE SET latest_date = excluded.latest_date
 WHERE excluded.latest_date > thread_role_pages.latest_date;

INSERT INTO thread_role_pages (role, account_id, thread_id, latest_date)
SELECT 'starred', m.account_id, m.thread_id, MAX(m.sort_date)
  FROM messages m
 WHERE (m.flags & 2) != 0
 GROUP BY m.account_id, m.thread_id
ON CONFLICT(role, account_id, thread_id) DO UPDATE SET latest_date = excluded.latest_date
 WHERE excluded.latest_date > thread_role_pages.latest_date;

INSERT INTO thread_role_pages (role, account_id, thread_id, latest_date)
SELECT COALESCE(l.role, CASE lower(l.name)
               WHEN 'inbox' THEN 'inbox'
               WHEN 'sent' THEN 'sent'
               WHEN 'draft' THEN 'drafts'
               WHEN 'drafts' THEN 'drafts'
               WHEN 'trash' THEN 'trash'
               WHEN 'spam' THEN 'spam'
               WHEN 'all' THEN 'all_mail'
               WHEN 'all mail' THEN 'all_mail'
               WHEN 'starred' THEN 'starred'
           END), m.account_id, m.thread_id, MAX(m.sort_date)
  FROM messages m
  JOIN message_labels ml ON ml.message_id = m.id
  JOIN labels l ON l.id = ml.label_id
 WHERE l.kind = 'system' AND COALESCE(l.role, CASE lower(l.name)
               WHEN 'inbox' THEN 'inbox'
               WHEN 'sent' THEN 'sent'
               WHEN 'draft' THEN 'drafts'
               WHEN 'drafts' THEN 'drafts'
               WHEN 'trash' THEN 'trash'
               WHEN 'spam' THEN 'spam'
               WHEN 'all' THEN 'all_mail'
               WHEN 'all mail' THEN 'all_mail'
               WHEN 'starred' THEN 'starred'
           END) NOT IN ('all_mail', 'starred')
 GROUP BY 1, m.account_id, m.thread_id
ON CONFLICT(role, account_id, thread_id) DO UPDATE SET latest_date = excluded.latest_date
 WHERE excluded.latest_date > thread_role_pages.latest_date;
