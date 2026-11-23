//! The peer REST client as the remote half of the listing cache protocol (`s3lite_metacache::MetacachePeer`): the cache
//! crate owns the trait so it does not depend on the client, this stem adapts `peerRESTClient` (a type of the rpc-client
//! crate, so the trait is implemented on a local newtype: the orphan rule allows no impl of a foreign trait for it here).
#![warn(unused_must_use)]
use anyhow::anyhow;
use async_trait::async_trait;
use crate::cmd::peer_rest_client::PeerRESTClientRoot;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::cmd::ListPathOptions;
use crate::cmd::MetacachePeerClient;
use s3lite_rpc_client::cmd::PeerRESTClient;
use s3lite_metacache::cmd::Metacache;
use anyhow::Result;
use s3lite_ctx::Ctx;
pub use s3lite_metacache::{MetacachePeer, MetacachePeerRef};


#[async_trait::async_trait]
impl MetacachePeer for MetacachePeerClient {
    async fn update_metacache_listing(&self, ctx: &Ctx, m: Metacache) -> Result<Metacache> {
        PeerRESTClient::update_metacache_listing(self.0.as_ref(), ctx, m).await
    }

    async fn get_metacache_listing(&self, ctx: &Ctx, o: ListPathOptions) -> Result<Metacache> {
        PeerRESTClient::get_metacache_listing(self.0.as_ref(), ctx, o).await
    }
}

