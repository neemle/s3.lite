use crate::prelude::Result;
use futures::future::BoxFuture;
use crate::cmd::metacache_entries::MetaCacheEntry;

// Resolver is the callback of `mergeEntryChannelsWithResolver` that resolves a group of entries with the same name.
pub(super) type Resolver<'a, 'r> =
    &'a mut (dyn FnMut(Vec<MetaCacheEntry>) -> BoxFuture<'r, Result<Option<MetaCacheEntry>>> + Send + 'r);
