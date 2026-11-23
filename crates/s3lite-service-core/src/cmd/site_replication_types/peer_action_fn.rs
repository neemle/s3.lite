use crate::prelude::*;
use crate::admin_types;
use futures::future::BoxFuture;

pub type PeerActionFn<'a> = Box<dyn Fn(String, admin_types::PeerInfo) -> BoxFuture<'a, Result<()>> + Send + Sync + 'a>;
