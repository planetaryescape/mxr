CREATE INDEX IF NOT EXISTS idx_semantic_embedding_page
    ON semantic_embeddings(profile_id, dimensions, chunk_id);
DROP INDEX IF EXISTS idx_semantic_embeddings_profile_id;
