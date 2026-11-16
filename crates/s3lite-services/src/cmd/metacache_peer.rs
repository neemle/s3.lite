//! The peer REST client as the remote half of the listing cache protocol (`s3lite_metacache::MetacachePeer`): the cache
//! crate owns the trait so it does not depend on the client, this stem adapts `peerRESTClient` (a type of the rpc-client
//! crate, so the trait is implemented on a local newtype: the orphan rule allows no impl of a foreign trait for it here).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use super::metacache::metacache;
use anyhow::Result;
use std::sync::Arc;
use s3lite_ctx::Ctx;
pub use s3lite_metacache::{MetacachePeer, MetacachePeerRef};

/// The peer that owns a listing cache, as the cache crate sees it.
pub struct MetacachePeerClient(pub Arc<peerRESTClient>);

#[async_trait::async_trait]
impl MetacachePeer for MetacachePeerClient {
    async fn UpdateMetacacheListing(&self, ctx: &Ctx, m: metacache) -> Result<metacache> {
        peerRESTClient::UpdateMetacacheListing(self.0.as_ref(), ctx, m).await
    }

    async fn GetMetacacheListing(&self, ctx: &Ctx, o: listPathOptions) -> Result<metacache> {
        peerRESTClient::GetMetacacheListing(self.0.as_ref(), ctx, o).await
    }
}

// metacachePeer is the peer a listing cache entry is kept alive on: the remote node, or (`None`) the local manager.
pub fn metacachePeer(client: Option<Arc<peerRESTClient>>, local: &Arc<metacacheManager>) -> MetacachePeerRef {
    match client {
        Some(c) => Arc::new(MetacachePeerClient(c)),
        None => local.local_peer(),
    }
}
