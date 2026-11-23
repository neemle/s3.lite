use crate::prelude::Result;
use futures::future::BoxFuture;
use crate::cmd::metacache_stream::MetacacheBlock;

// nextBlock callback type of newMetacacheBlockWriter.
pub(crate) type MetacacheNextBlockFn = Box<dyn for<'a> FnMut(&'a mut MetacacheBlock) -> BoxFuture<'a, Result<()>> + Send>;
