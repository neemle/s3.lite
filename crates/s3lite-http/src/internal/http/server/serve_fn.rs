use crate::prelude::Result;
use futures::future::BoxFuture;

// ServeFn - the `serve func() error` returned by Server.Init
pub(crate) type ServeFn = Box<dyn FnOnce() -> BoxFuture<'static, Result<()>> + Send>;
