use crate::cmd::metacache_entries::MetaCacheEntriesSorted;
use crate::prelude::Error;
use futures::future::BoxFuture;

// gatherResultsFn is the func() (metaCacheEntriesSorted, error) returned by gatherResults.
pub(crate) type GatherResultsFn = Box<dyn FnOnce() -> BoxFuture<'static, (MetaCacheEntriesSorted, Option<Error>)> + Send>;
