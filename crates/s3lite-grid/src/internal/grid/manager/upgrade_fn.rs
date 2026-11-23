use crate::internal::grid::grid::NetConn;
use crate::prelude::Result;
use futures::future::BoxFuture;

pub type UpgradeFn = Box<dyn FnOnce(Vec<(String, String)>) -> BoxFuture<'static, Result<NetConn>> + Send>;
