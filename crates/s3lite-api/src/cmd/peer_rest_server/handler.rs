use crate::prelude::*;
use crate::cmd::rest_kit::RestReq;
use futures::future::{BoxFuture};
use crate::cmd::peer_rest_server::PeerRESTServer;
use crate::cmd::peer_rest_server::reply::Reply;

pub(super) type Handler = fn(Arc<PeerRESTServer>, RestReq) -> BoxFuture<'static, Reply>;
