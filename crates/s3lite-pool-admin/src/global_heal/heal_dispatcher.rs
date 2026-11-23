use crate::*;
use futures::future::BoxFuture;
use futures::FutureExt;
use crate::global_heal::entry_healer::EntryHealer;

// Starts the healing of the entries a bucket listing reports, one task per entry, as worker tickets are available.
#[derive(Clone)]
pub struct HealDispatcher {
    pub(super) healer: EntryHealer,
    pub(super) bucket: String,
}

impl HealDispatcher {
pub(super) fn dispatch(&self, entry: MetaCacheEntry) -> BoxFuture<'static, ()> {
        let healer = self.healer.clone();
        let bucket = self.bucket.clone();
        async move {
            healer.workers.take().await;
            tokio::spawn(healer.heal(bucket, entry));
        }.boxed()
    }

// The entry the drives agree on, else any entry found: proceed to heal nonetheless.
    pub(super) fn resolve_partial(&self, entries: &mut MetaCacheEntries) -> MetaCacheEntry {
        let mut params = MetadataResolutionParams {
            dir_quorum: 1,
            obj_quorum: 1,
            bucket: self.bucket.clone(),
            ..Default::default()
        };
        match entries.resolve(&mut params) {
            (Some(found), true) => found,
            // check if we can get one entry at least
            _ => entries.first_found().0.unwrap().clone(),
        }
    }
}
