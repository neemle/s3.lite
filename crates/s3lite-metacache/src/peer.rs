//! The peer that owns a bucket's listing cache (the remote half of the cache protocol).
//!
//! A listing cache lives on the node chosen by a hash of its bucket and prefix. The other nodes keep it alive and read its
//! state through two calls of the peer REST client; this crate owns the trait so it does not depend on the client (rank R6
//! sibling), and the root implements it for `peerRESTClient`. The local node (Go: a nil client) is the manager of the
//! object layer itself, [`metacacheManager::local_peer`](crate::cmd::metacacheManager::local_peer).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::cmd::metacache::metacache;
use crate::cmd::listPathOptions;
use s3lite_ctx::Ctx;

/// Remote peer that holds a listing cache.
#[async_trait::async_trait]
pub trait MetacachePeer: Send + Sync {
    /// `peerRESTClient.UpdateMetacacheListing`: report the state of `m`, answered with the owner's merged state.
    async fn UpdateMetacacheListing(&self, ctx: &Ctx, m: metacache) -> anyhow::Result<metacache>;
    /// `peerRESTClient.GetMetacacheListing`: ask for the cache that serves `o`.
    async fn GetMetacacheListing(&self, ctx: &Ctx, o: listPathOptions) -> anyhow::Result<metacache>;
}

/// The peer that owns a listing: a remote node, or the local manager.
pub type MetacachePeerRef = std::sync::Arc<dyn MetacachePeer>;
