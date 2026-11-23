use crate::prelude::*;
use crate::*;

// What a listing hands every entry it found to.
pub type MetaCacheEntryCallback = Arc<dyn Fn(MetaCacheEntry) -> futures::future::BoxFuture<'static, ()> + Send + Sync>;
