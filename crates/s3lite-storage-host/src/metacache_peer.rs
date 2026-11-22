//! The peer REST client as the remote half of the listing cache protocol (`s3lite_metacache::MetacachePeer`): the cache
//! crate owns the trait so it does not depend on the client, this stem adapts `peerRESTClient` (a type of the rpc-client
//! crate, so the trait is implemented on a local newtype: the orphan rule allows no impl of a foreign trait for it here).
#![warn(unused_must_use)]
use s3lite_metacache::cmd::ListPathOptions;
use s3lite_service_core::cmd::MetacachePeerClient;
use s3lite_rpc_client::cmd::PeerRESTClient;
use s3lite_metacache::cmd::Metacache;
use anyhow::Result;
use std::sync::Arc;
use s3lite_ctx::Ctx;
pub use s3lite_metacache::{MetacachePeer, MetacachePeerRef};



