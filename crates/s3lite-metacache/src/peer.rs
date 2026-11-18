//! The peer that owns a bucket's listing cache (the remote half of the cache protocol).
//!
//! A listing cache lives on the node chosen by a hash of its bucket and prefix. The other nodes keep it alive and read its
//! state through two calls of the peer REST client; this crate owns the trait so it does not depend on the client (rank R6
//! sibling), and the root implements it for `peerRESTClient`. The local node (Go: a nil client) is the manager of the
//! object layer itself, [`metacacheManager::local_peer`](crate::cmd::metacacheManager::local_peer).
#![warn(unused_must_use)]
use crate::cmd::metacache::Metacache;
use crate::cmd::ListPathOptions;
use s3lite_ctx::Ctx;

/// Remote peer that holds a listing cache.
#[async_trait::async_trait]
pub trait MetacachePeer: Send + Sync {
    /// `peerRESTClient.UpdateMetacacheListing`: report the state of `m`, answered with the owner's merged state.
    async fn update_metacache_listing(&self, ctx: &Ctx, cache: Metacache) -> anyhow::Result<Metacache>;
    /// `peerRESTClient.GetMetacacheListing`: ask for the cache that serves `o`.
    async fn get_metacache_listing(&self, ctx: &Ctx, options: ListPathOptions) -> anyhow::Result<Metacache>;
}

/// The peer that owns a listing: a remote node, or the local manager.
pub type MetacachePeerRef = std::sync::Arc<dyn MetacachePeer>;
