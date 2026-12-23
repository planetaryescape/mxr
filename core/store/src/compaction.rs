//! Database file space: how much free pages hold, rewriting the file to hand
//! them back, and releasing pages freed later in small steps.

use crate::Store;

/// Page accounting for the database file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StoreSpace {
    pub page_size: u64,
    pub page_count: u64,
    pub free_pages: u64,
    /// `auto_vacuum = INCREMENTAL`: free pages can go back to the disk
    /// without rewriting the file.
    pub incremental_vacuum: bool,
}

impl StoreSpace {
    pub fn database_bytes(&self) -> u64 {
        self.page_size * self.page_count
    }

    pub fn reclaimable_bytes(&self) -> u64 {
        self.page_size * self.free_pages
    }

    /// A rewrite builds a temporary copy of the live pages and writes them
    /// through the WAL, so it needs about twice the live size free.
    pub fn rewrite_needs_bytes(&self) -> u64 {
        2 * (self.database_bytes() - self.reclaimable_bytes())
    }
}

const INCREMENTAL: i64 = 2;

impl Store {
    pub async fn space(&self) -> Result<StoreSpace, sqlx::Error> {
        let (page_size, page_count, free_pages, auto_vacuum): (i64, i64, i64, i64) =
            sqlx::query_as(
                "SELECT (SELECT page_size FROM pragma_page_size),
                        (SELECT page_count FROM pragma_page_count),
                        (SELECT freelist_count FROM pragma_freelist_count),
                        (SELECT auto_vacuum FROM pragma_auto_vacuum)",
            )
            .fetch_one(self.writer())
            .await?;
        Ok(StoreSpace {
            page_size: page_size.max(0).unsigned_abs(),
            page_count: page_count.max(0).unsigned_abs(),
            free_pages: free_pages.max(0).unsigned_abs(),
            incremental_vacuum: auto_vacuum == INCREMENTAL,
        })
    }

    /// Rewrite the file without its free pages and switch to incremental
    /// vacuum, so later frees can return to the disk without another rewrite.
    /// It holds the single writer connection for the whole rewrite. A reader
    /// that still holds the WAL keeps it at its size until a later checkpoint.
    pub async fn compact(&self) -> Result<(), sqlx::Error> {
        sqlx::raw_sql("PRAGMA auto_vacuum = INCREMENTAL; VACUUM;")
            .execute(self.writer())
            .await?;
        let (busy, _, _): (i64, i64, i64) = sqlx::query_as("PRAGMA wal_checkpoint(TRUNCATE)")
            .fetch_one(self.writer())
            .await?;
        if busy != 0 {
            tracing::warn!("compaction could not truncate the WAL while a reader held it");
        }
        Ok(())
    }

    /// Hand up to `pages` free pages back to the disk. Does nothing until
    /// [`Self::compact`] has turned on incremental vacuum. Returns the pages
    /// released.
    pub async fn release_free_pages(&self, pages: u32) -> Result<u64, sqlx::Error> {
        let before = self.space().await?;
        if pages == 0 || !before.incremental_vacuum || before.free_pages == 0 {
            return Ok(0);
        }
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
            "PRAGMA incremental_vacuum({pages})"
        )))
        .execute(self.writer())
        .await?;
        let after = self.space().await?;
        Ok(before.free_pages.saturating_sub(after.free_pages))
    }
}

#[cfg(test)]
mod tests;
