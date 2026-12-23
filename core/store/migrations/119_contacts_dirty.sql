CREATE TABLE IF NOT EXISTS contacts_dirty (
    seq INTEGER PRIMARY KEY,
    account_id TEXT NOT NULL,
    email TEXT NOT NULL
);

INSERT INTO contacts_dirty (account_id, email)
SELECT account_id, email FROM contacts
UNION SELECT account_id, lower(from_email) FROM messages
WHERE direction = 'inbound' AND from_email != ''
UNION SELECT account_id, email FROM outbound_recipients;

CREATE INDEX IF NOT EXISTS idx_reply_pairs_contact_refresh
ON reply_pairs(account_id, lower(counterparty_email))
WHERE direction = 'i_replied' AND counterparty_email != '';

CREATE TRIGGER IF NOT EXISTS contacts_dirty_message_insert AFTER INSERT ON messages
BEGIN
    INSERT INTO contacts_dirty (account_id, email)
    SELECT NEW.account_id, lower(NEW.from_email)
    WHERE NEW.direction = 'inbound' AND NEW.from_email != ''
    UNION
    SELECT NEW.account_id, lower(json_extract(a.value, '$.email'))
    FROM json_each(json_array(json(NEW.to_addrs), json(NEW.cc_addrs), json(NEW.bcc_addrs))) lists,
        json_each(lists.value) a
    WHERE NEW.direction = 'outbound' AND json_extract(a.value, '$.email') IS NOT NULL;
END;

CREATE TRIGGER IF NOT EXISTS contacts_dirty_message_update
AFTER UPDATE OF account_id, from_name, from_email, date, direction, list_id, to_addrs, cc_addrs, bcc_addrs ON messages
WHEN OLD.account_id IS NOT NEW.account_id OR OLD.from_name IS NOT NEW.from_name
    OR OLD.from_email IS NOT NEW.from_email OR OLD.date IS NOT NEW.date
    OR OLD.direction IS NOT NEW.direction OR OLD.list_id IS NOT NEW.list_id
    OR OLD.to_addrs IS NOT NEW.to_addrs OR OLD.cc_addrs IS NOT NEW.cc_addrs
    OR OLD.bcc_addrs IS NOT NEW.bcc_addrs
BEGIN
    INSERT INTO contacts_dirty (account_id, email)
    SELECT OLD.account_id, lower(OLD.from_email) WHERE OLD.from_email != ''
    UNION
    SELECT NEW.account_id, lower(NEW.from_email) WHERE NEW.from_email != ''
    UNION
    SELECT OLD.account_id, lower(json_extract(a.value, '$.email'))
    FROM json_each(json_array(json(OLD.to_addrs), json(OLD.cc_addrs), json(OLD.bcc_addrs))) lists,
        json_each(lists.value) a
    WHERE json_extract(a.value, '$.email') IS NOT NULL
    UNION
    SELECT NEW.account_id, lower(json_extract(a.value, '$.email'))
    FROM json_each(json_array(json(NEW.to_addrs), json(NEW.cc_addrs), json(NEW.bcc_addrs))) lists,
        json_each(lists.value) a
    WHERE json_extract(a.value, '$.email') IS NOT NULL;
END;

CREATE TRIGGER IF NOT EXISTS contacts_dirty_message_delete AFTER DELETE ON messages
BEGIN
    INSERT INTO contacts_dirty (account_id, email)
    SELECT OLD.account_id, lower(OLD.from_email) WHERE OLD.from_email != ''
    UNION
    SELECT OLD.account_id, lower(json_extract(a.value, '$.email'))
    FROM json_each(json_array(json(OLD.to_addrs), json(OLD.cc_addrs), json(OLD.bcc_addrs))) lists,
        json_each(lists.value) a
    WHERE json_extract(a.value, '$.email') IS NOT NULL;
END;

CREATE TRIGGER IF NOT EXISTS contacts_dirty_reply_pair_insert AFTER INSERT ON reply_pairs
WHEN NEW.direction = 'i_replied' AND NEW.counterparty_email != ''
BEGIN
    INSERT INTO contacts_dirty (account_id, email)
    VALUES (NEW.account_id, lower(NEW.counterparty_email));
END;

CREATE TRIGGER IF NOT EXISTS contacts_dirty_reply_pair_update
AFTER UPDATE OF account_id, counterparty_email, direction, latency_seconds ON reply_pairs
WHEN OLD.account_id IS NOT NEW.account_id
    OR OLD.counterparty_email IS NOT NEW.counterparty_email
    OR OLD.direction IS NOT NEW.direction
    OR OLD.latency_seconds IS NOT NEW.latency_seconds
BEGIN
    INSERT INTO contacts_dirty (account_id, email)
    SELECT OLD.account_id, lower(OLD.counterparty_email)
    WHERE OLD.direction = 'i_replied' AND OLD.counterparty_email != ''
    UNION
    SELECT NEW.account_id, lower(NEW.counterparty_email)
    WHERE NEW.direction = 'i_replied' AND NEW.counterparty_email != '';
END;

CREATE TRIGGER IF NOT EXISTS contacts_dirty_reply_pair_delete AFTER DELETE ON reply_pairs
WHEN OLD.direction = 'i_replied' AND OLD.counterparty_email != ''
BEGIN
    INSERT INTO contacts_dirty (account_id, email)
    VALUES (OLD.account_id, lower(OLD.counterparty_email));
END;
