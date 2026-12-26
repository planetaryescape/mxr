UPDATE contact_commitments
SET status = 'expired'
WHERE direction = 'theirs'
  AND status = 'open'
  AND (
    EXISTS (
      SELECT 1 FROM messages evidence
      WHERE evidence.id = contact_commitments.evidence_msg_id
        AND evidence.direction = 'outbound'
    )
    OR (
      id GLOB 'ask_*'
      AND EXISTS (
        SELECT 1
        FROM mail_assessments a, json_each(a.assessment_json, '$.units') unit
        WHERE a.message_id = contact_commitments.evidence_msg_id
          AND a.policy_version GLOB 'asks-*'
          AND json_extract(unit.value, '$.answer') = 'you_asked_them'
      )
    )
  );

DELETE FROM draft_commitment_candidates WHERE direction = 'theirs';
