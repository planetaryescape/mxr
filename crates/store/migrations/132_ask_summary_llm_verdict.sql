DROP VIEW IF EXISTS ask_view_summary_projection;
CREATE VIEW ask_view_summary_projection AS
SELECT message_id, account_id, policy_version, input_revision,
    json_object(
        'message_id', message_id,
        'input_fingerprint', input_fingerprint,
        'owner_authored', CASE json_extract(assessment_json, '$.facts.owner_authored')
            WHEN 1 THEN json('true') WHEN 0 THEN json('false') ELSE NULL END,
        'context_token', json_extract(assessment_json, '$.context_token'),
        'answers', json((SELECT json_group_array(json_extract(u.value, '$.answer'))
            FROM json_each(assessment_json, '$.units') u)),
        'llm_verdict', json_extract(assessment_json, '$.llm_verdict')
    ) AS summary_json
FROM mail_assessments WHERE policy_version LIKE 'asks-%';
