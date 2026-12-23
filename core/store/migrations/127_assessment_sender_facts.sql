UPDATE assessment_sender_inputs SET facts_revision = revision WHERE facts_revision IS NULL;
CREATE INDEX IF NOT EXISTS idx_assessment_sender_unsettled ON assessment_sender_inputs(account_id, email)
WHERE facts IS NULL OR facts_revision IS NULL OR revision > facts_revision;
