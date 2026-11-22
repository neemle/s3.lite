//! Items lowered out of `cmd/metacache_peer` so that the crates form a DAG (services split, phase A).

use s3lite_metacache::cmd::MetacacheManager;
use s3lite_rpc_client::cmd::PeerRESTClient;
use super::metacache::Metacache;
use anyhow::Result;
use std::sync::Arc;
use s3lite_ctx::Ctx;
pub use s3lite_metacache::{MetacachePeer, MetacachePeerRef};

/// The peer that owns a listing cache, as the cache crate sees it.
pub struct MetacachePeerClient(pub Arc<PeerRESTClient>);

// metacachePeer is the peer a listing cache entry is kept alive on: the remote node, or (`None`) the local manager.
pub fn metacache_peer(client: Option<Arc<PeerRESTClient>>, local: &Arc<MetacacheManager>) -> MetacachePeerRef {
    client.map_or_else(|| local.local_peer(), |c| Arc::new(MetacachePeerClient(c)))
}
