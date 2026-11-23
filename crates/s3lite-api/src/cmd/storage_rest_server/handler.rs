use std::sync::Arc;
use futures::future::BoxFuture;
use crate::cmd::rest_kit::RestReq;
use crate::cmd::storage_rest_server::StorageRESTServer;
use crate::cmd::storage_rest_server::reply::Reply;

pub(super) type Handler = fn(Arc<StorageRESTServer>, RestReq) -> BoxFuture<'static, Reply>;
