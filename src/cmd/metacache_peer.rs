//! The peer REST client as the remote half of the listing cache protocol (`s3lite_metacache::MetacachePeer`): the cache
//! crate owns the trait so it does not depend on the client, this stem implements it for `peerRESTClient`.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use super::metacache::metacache;
use anyhow::Result;
use std::sync::Arc;
use s3lite_ctx::Ctx;
pub use s3lite_metacache::{MetacachePeer, MetacachePeerRef};

#[async_trait::async_trait]
impl MetacachePeer for peerRESTClient {
    async fn UpdateMetacacheListing(&self, ctx: &Ctx, m: metacache) -> Result<metacache> {
        peerRESTClient::UpdateMetacacheListing(Some(self), ctx, m).await
    }

    async fn GetMetacacheListing(&self, ctx: &Ctx, o: listPathOptions) -> Result<metacache> {
        peerRESTClient::GetMetacacheListing(Some(self), ctx, o).await
    }
}

crate::impl_RoundTripper_serde!(metacache);

// metacachePeer is the remote peer a listing cache entry is kept alive on (`None`: the local node).
pub fn metacachePeer(client: Option<Arc<peerRESTClient>>) -> MetacachePeerRef {
    client.map(|c| c as Arc<dyn MetacachePeer>)
}
