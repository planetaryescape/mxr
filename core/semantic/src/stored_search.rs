use super::{
    best_hits, blob_to_f32s, SemanticChunkSourceKind, SemanticHit, SemanticProfileRecord,
    MAX_SEARCH_CANDIDATES, SNIPPET_CHARS,
};
use anyhow::{ensure, Result};
use hnsw_rs::prelude::{DistCosine, Distance};
use mxr_store::Store;

pub(super) async fn search_large_profile(
    store: &Store,
    profile: &SemanticProfileRecord,
    query: &[f32],
    allowed: &[SemanticChunkSourceKind],
    limit: usize,
    page_size: u32,
) -> Result<Option<Vec<SemanticHit>>> {
    let limit = limit.min(MAX_SEARCH_CANDIDATES);
    if limit == 0 || allowed.is_empty() {
        return Ok(Some(Vec::new()));
    }
    let mut after = None;
    let mut hits = Vec::<SemanticHit>::new();
    loop {
        let mut page = store
            .list_semantic_index_rows_after(
                &profile.id,
                profile.dimensions,
                after.as_ref(),
                SNIPPET_CHARS,
                page_size,
            )
            .await?;
        let last = page.len() < page_size as usize;
        if last && after.is_none() {
            return Ok(None);
        }
        if page.is_empty() {
            break;
        }
        after = page.last().map(|row| row.chunk_id.clone());
        page.retain(|row| allowed.contains(&row.source_kind));
        if page.is_empty() {
            if last {
                break;
            }
            continue;
        }
        let query = query.to_vec();
        let allowed = allowed.to_vec();
        hits = tokio::task::spawn_blocking(move || -> Result<_> {
            ensure!(
                page.iter().all(|row| row.vector.len() == query.len() * 4),
                "semantic vector width mismatch"
            );
            let candidates = page.into_iter().map(|row| SemanticHit {
                message_id: row.message_id,
                score: 1.0 - DistCosine.eval(&query, &blob_to_f32s(&row.vector)),
                chunk_id: row.chunk_id,
                source_kind: row.source_kind,
                snippet: row.snippet,
            });
            Ok(best_hits(
                hits.into_iter().chain(candidates),
                &allowed,
                limit,
            ))
        })
        .await??;
        if last {
            break;
        }
    }
    Ok(Some(hits))
}
