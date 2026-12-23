UPDATE todos
SET looks_done_message_id = NULL, looks_done_reason = NULL
WHERE looks_done_message_id IS NOT NULL OR looks_done_reason IS NOT NULL;
