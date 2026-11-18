//! The peer REST client as the remote half of the listing cache protocol (`s3lite_metacache::MetacachePeer`): the cache
//! crate owns the trait so it does not depend on the client, this stem adapts `peerRESTClient` (a type of the rpc-client
//! crate, so the trait is implemented on a local newtype: the orphan rule allows no impl of a foreign trait for it here).
#![warn(unused_must_use)]
use super::*;
use super::metacache::Metacache;
use anyhow::Result;
use std::sync::Arc;
use s3lite_ctx::Ctx;
pub use s3lite_metacache::{MetacachePeer, MetacachePeerRef};

/// The peer that owns a listing cache, as the cache crate sees it.
pub(crate) struct MetacachePeerClient(pub Arc<PeerRESTClient>);

#[async_trait::async_trait]
impl MetacachePeer for MetacachePeerClient {
    async fn update_metacache_listing(&self, ctx: &Ctx, m: Metacache) -> Result<Metacache> {
        PeerRESTClient::update_metacache_listing(self.0.as_ref(), ctx, m).await
    }

    async fn get_metacache_listing(&self, ctx: &Ctx, o: ListPathOptions) -> Result<Metacache> {
        PeerRESTClient::get_metacache_listing(self.0.as_ref(), ctx, o).await
    }
}

// metacachePeer is the peer a listing cache entry is kept alive on: the remote node, or (`None`) the local manager.
pub(crate) fn metacache_peer(client: Option<Arc<PeerRESTClient>>, local: &Arc<MetacacheManager>) -> MetacachePeerRef {
    client.map_or_else(|| local.local_peer(), |c| Arc::new(MetacachePeerClient(c)))
}
