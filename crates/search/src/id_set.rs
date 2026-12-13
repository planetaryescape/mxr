use std::collections::HashSet;
use std::sync::Arc;
use tantivy::query::{
    BitSetDocSet, ConstScorer, EnableScoring, Explanation, Query, Scorer, TermSetQuery, Weight,
};
use tantivy::schema::{Field, IndexRecordOption};
use tantivy::{BitSet, DocId, DocSet, Score, SegmentReader, TantivyError, Term, TERMINATED};

#[derive(Clone, Debug)]
pub(crate) struct IdSetQuery {
    field: Field,
    terms: Arc<HashSet<Term>>,
}

impl IdSetQuery {
    pub(crate) fn new(field: Field, ids: impl Iterator<Item = String>) -> Self {
        let terms = ids.map(|id| Term::from_field_text(field, &id)).collect();
        Self {
            field,
            terms: Arc::new(terms),
        }
    }

    fn should_scan(&self, searcher: &tantivy::Searcher) -> tantivy::Result<bool> {
        let mut term_count = 0;
        for segment in searcher.segment_readers() {
            term_count += segment.inverted_index(self.field)?.terms().num_terms();
        }
        Ok(term_count > 0 && self.terms.len() >= term_count.div_ceil(3))
    }
}

impl Query for IdSetQuery {
    fn weight(&self, scoring: EnableScoring<'_>) -> tantivy::Result<Box<dyn Weight>> {
        if let Some(searcher) = scoring.searcher() {
            if !scoring.is_scoring_enabled() && self.should_scan(searcher)? {
                return Ok(Box::new(self.clone()));
            }
        }
        TermSetQuery::new(self.terms.iter().cloned()).weight(scoring)
    }

    fn query_terms<'a>(&'a self, visitor: &mut dyn FnMut(&'a Term, bool)) {
        for term in self.terms.iter() {
            visitor(term, false);
        }
    }
}

impl Weight for IdSetQuery {
    fn scorer(&self, reader: &SegmentReader, boost: Score) -> tantivy::Result<Box<dyn Scorer>> {
        let index = reader.inverted_index(self.field)?;
        let mut terms = index.terms().stream()?;
        let mut term = Term::from_field_text(self.field, "");
        let mut matches = BitSet::with_max_value(reader.max_doc());
        while terms.advance() {
            term.set_bytes(terms.key());
            if !self.terms.contains(&term) {
                continue;
            }
            let mut docs =
                index.read_postings_from_terminfo(terms.value(), IndexRecordOption::Basic)?;
            while docs.doc() != TERMINATED {
                matches.insert(docs.doc());
                docs.advance();
            }
        }
        Ok(Box::new(ConstScorer::new(
            BitSetDocSet::from(matches),
            boost,
        )))
    }

    fn explain(&self, reader: &SegmentReader, doc: DocId) -> tantivy::Result<Explanation> {
        if doc < reader.max_doc() && self.scorer(reader, 1.0)?.seek(doc) == doc {
            Ok(Explanation::new("ID in selection", 1.0))
        } else {
            Err(TantivyError::InvalidArgument("ID outside selection".into()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tantivy::collector::{DocSetCollector, TopDocs};
    use tantivy::merge_policy::NoMergePolicy;
    use tantivy::schema::{Schema, STRING};
    use tantivy::{doc, Index, TantivyDocument};

    #[test]
    fn small_and_large_id_sets_match_tantivy_across_segments() -> tantivy::Result<()> {
        let mut schema = Schema::builder();
        let field = schema.add_text_field("id", STRING);
        let index = Index::create_in_ram(schema.build());
        let mut writer = index.writer_with_num_threads::<TantivyDocument>(1, 20_000_000)?;
        writer.set_merge_policy(Box::new(NoMergePolicy));
        for ids in [["a", "a", "b", "c"], ["a", "d", "e", "removed"]] {
            for id in ids {
                writer.add_document(doc!(field => id))?;
            }
            writer.commit()?;
        }
        writer.delete_term(Term::from_field_text(field, "removed"));
        writer.commit()?;
        let reader = index.reader()?;
        let searcher = reader.searcher();
        assert_eq!(searcher.segment_readers().len(), 2);

        for (ids, scan) in [
            (&[][..], false),
            (&["a", "a"], false),
            (&["a", "c", "removed", "missing"], true),
            (&["b", "c", "d", "e"], true),
        ] {
            let query = IdSetQuery::new(field, ids.iter().map(ToString::to_string));
            let reference =
                TermSetQuery::new(ids.iter().map(|id| Term::from_field_text(field, id)));
            assert_eq!(query.should_scan(&searcher)?, scan);
            assert_eq!(
                searcher.search(&query, &DocSetCollector)?,
                searcher.search(&reference, &DocSetCollector)?
            );
            let top = TopDocs::with_limit(10).order_by_score();
            assert_eq!(
                searcher.search(&query, &top)?,
                searcher.search(&reference, &top)?
            );
        }
        Ok(())
    }
}
