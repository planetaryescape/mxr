CREATE INDEX IF NOT EXISTS idx_mail_assessments_second_home
ON mail_assessments(account_id, policy_version, json_extract(assessment_json, '$.also.home'), message_id)
WHERE policy_version NOT LIKE 'asks-%' AND json_extract(assessment_json, '$.also.home') IS NOT NULL;
