use super::{
    blob_to_f32s, SemanticChunkSourceKind, SemanticHit, SemanticProfileRecord,
    MAX_SEARCH_CANDIDATES, SNIPPET_CHARS,
};
use anyhow::{ensure, Result};
use hnsw_rs::prelude::{DistCosine, Distance};
use mxr_store::Store;
use std::collections::HashMap;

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
        let page = store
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
        let query = query.to_vec();
        let allowed = allowed.to_vec();
        hits = tokio::task::spawn_blocking(move || -> Result<_> {
            let mut best = hits
                .into_iter()
                .map(|hit| (hit.message_id.clone(), hit))
                .collect::<HashMap<_, _>>();
            for row in page {
                if !allowed.contains(&row.source_kind) {
                    continue;
                }
                ensure!(
                    row.vector.len() == query.len() * 4,
                    "semantic vector width mismatch"
                );
                let score = 1.0 - DistCosine.eval(&query, &blob_to_f32s(&row.vector));
                if best
                    .get(&row.message_id)
                    .is_some_and(|hit| hit.score >= score)
                {
                    continue;
                }
                best.insert(
                    row.message_id.clone(),
                    SemanticHit {
                        message_id: row.message_id,
                        score,
                        chunk_id: row.chunk_id,
                        source_kind: row.source_kind,
                        snippet: row.snippet,
                    },
                );
            }
            let mut ranked = best.into_values().collect::<Vec<_>>();
            ranked.sort_unstable_by(|a, b| {
                b.score
                    .total_cmp(&a.score)
                    .then_with(|| a.chunk_id.0.cmp(&b.chunk_id.0))
            });
            ranked.truncate(limit);
            Ok(ranked)
        })
        .await??;
        if last {
            break;
        }
    }
    Ok(Some(hits))
}
