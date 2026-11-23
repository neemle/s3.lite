//! What the process state holds for IAM: the narrow ports of `s3lite-ports::hubs::iam` plus the two things whose types
//! live in this crate (the store of the identities and the batch policy snapshot). The IAM service itself is a crate of its
//! own (`s3lite-iam`); nothing in this crate names it.
#![warn(unused_must_use)]
use anyhow::Result;
use async_trait::async_trait;
use crate::cmd::app_state::AppState;
use crate::cmd::site_peer::peer_iam_revisions;
use s3lite_ctx::Ctx;
use s3lite_host_ports::hub_any::HubAny;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_ports::hubs::iam::IamHub;

/// The IAM revision protocol of a peer's call (site replication).
#[async_trait::async_trait]
pub trait IamRevisionProtocol: Send + Sync {
    async fn peer_iam_revisions(&self, app: &'static AppState, ctx: &Ctx, batch_json: &[u8]) -> Result<s3lite_sitepb::pb::IamRevisionsReply>;
}

/// The one object the process state holds for IAM; consumers upcast it to the narrow trait they need.
pub trait IamHandle: IamHub + IamRevisionProtocol + HubAny {}

impl<T: IamHub + IamRevisionProtocol + HubAny> IamHandle for T {}
