use std::fmt;
use std::future::Future;
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::Duration;
use tokio::sync::OnceCell;

const KEEP: Duration = Duration::from_secs(60);

type Raw = OnceCell<Arc<Vec<u8>>>;
type Slot = Mutex<Option<(String, Arc<Raw>)>>;

#[derive(Clone, Default)]
pub struct RecentMessage {
    slot: Arc<Slot>,
}

impl RecentMessage {
    pub async fn get_or_fetch<E, F>(&self, id: &str, fetch: F) -> Result<Arc<Vec<u8>>, E>
    where
        F: Future<Output = Result<Vec<u8>, E>>,
    {
        let raw = self.entry(id);
        raw.get_or_try_init(|| async {
            let bytes = Arc::new(fetch.await?);
            tokio::spawn(forget_later(
                Arc::downgrade(&self.slot),
                Arc::downgrade(&raw),
            ));
            Ok(bytes)
        })
        .await
        .cloned()
    }

    pub fn clear(&self) {
        *self.slot.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }

    fn entry(&self, id: &str) -> Arc<Raw> {
        let mut slot = self.slot.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((kept, raw)) = slot.as_ref() {
            if kept == id {
                return Arc::clone(raw);
            }
        }
        let raw = Arc::new(Raw::new());
        *slot = Some((id.to_string(), Arc::clone(&raw)));
        raw
    }
}

async fn forget_later(slot: Weak<Slot>, raw: Weak<Raw>) {
    tokio::time::sleep(KEEP).await;
    let (Some(slot), Some(raw)) = (slot.upgrade(), raw.upgrade()) else {
        return;
    };
    let mut slot = slot.lock().unwrap_or_else(PoisonError::into_inner);
    if slot
        .as_ref()
        .is_some_and(|(_, kept)| Arc::ptr_eq(kept, &raw))
    {
        *slot = None;
    }
}

impl fmt::Debug for RecentMessage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RecentMessage").finish_non_exhaustive()
    }
}

#[cfg(test)]
#[expect(clippy::unwrap_used, reason = "tests unwrap fixture setup")]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[derive(Default)]
    struct Server {
        fetches: AtomicUsize,
    }

    impl Server {
        async fn fetch(&self, reply: Result<&str, &'static str>) -> Result<Vec<u8>, &'static str> {
            self.fetches.fetch_add(1, Ordering::SeqCst);
            tokio::time::sleep(Duration::from_millis(10)).await;
            reply.map(|text| text.as_bytes().to_vec())
        }

        fn fetches(&self) -> usize {
            self.fetches.load(Ordering::SeqCst)
        }
    }

    #[tokio::test(start_paused = true)]
    async fn simultaneous_and_repeated_reads_share_one_download() {
        let (recent, server) = (RecentMessage::default(), Server::default());
        let (first, second) = tokio::join!(
            recent.get_or_fetch("a", server.fetch(Ok("A"))),
            recent.get_or_fetch("a", server.fetch(Ok("A"))),
        );
        assert_eq!(*first.unwrap(), b"A");
        assert_eq!(*second.unwrap(), b"A");
        recent
            .get_or_fetch("a", server.fetch(Ok("A")))
            .await
            .unwrap();
        assert_eq!(server.fetches(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn another_message_replaces_the_kept_one() {
        let (recent, server) = (RecentMessage::default(), Server::default());
        let first = recent
            .get_or_fetch("a", server.fetch(Ok("A")))
            .await
            .unwrap();
        let second = recent
            .get_or_fetch("b", server.fetch(Ok("B")))
            .await
            .unwrap();
        assert_eq!(*second, b"B");
        assert_eq!(Arc::strong_count(&first), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn the_message_leaves_memory_after_a_minute() {
        let (recent, server) = (RecentMessage::default(), Server::default());
        let raw = recent
            .get_or_fetch("a", server.fetch(Ok("A")))
            .await
            .unwrap();
        tokio::time::sleep(KEEP + Duration::from_secs(1)).await;
        assert_eq!(Arc::strong_count(&raw), 1);
        recent
            .get_or_fetch("a", server.fetch(Ok("A")))
            .await
            .unwrap();
        assert_eq!(server.fetches(), 2);
    }

    #[tokio::test(start_paused = true)]
    async fn a_failed_download_is_tried_again() {
        let (recent, server) = (RecentMessage::default(), Server::default());
        let failed = recent.get_or_fetch("a", server.fetch(Err("offline"))).await;
        assert_eq!(failed, Err("offline"));
        let raw = recent
            .get_or_fetch("a", server.fetch(Ok("A")))
            .await
            .unwrap();
        assert_eq!(*raw, b"A");
    }
}
