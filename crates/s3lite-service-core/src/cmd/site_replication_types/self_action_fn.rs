use crate::prelude::*;
use futures::future::BoxFuture;

pub type SelfActionFn<'a> = Box<dyn Fn() -> BoxFuture<'a, Result<()>> + Send + Sync + 'a>;
