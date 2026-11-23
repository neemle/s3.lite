use s3lite_ports::cmd::*;
use s3lite_services::cmd::{AppState, BucketsState, InfraState};
use crate::services_server::{ROOT_ACCESS_KEY, ROOT_SECRET_KEY, TestServer};
use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper_util::rt::{TokioExecutor, TokioIo};
use s3lite_admin_types::PeerSite;
use s3lite_ctx::Ctx;
use s3lite_services::cmd::site_rpc_backend::SiteRpc;
use s3lite_sitepb::{Perm, SiteBackend, pb};
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::net::TcpListener;
use tokio::task::{JoinHandle, JoinSet};
use tonic::Status;
use tower::Service;
use crate::site_pair::faults::Faults;

/// The site backend of a site behind the faults.
pub(super) struct FaultyBackend {
    pub(super) inner: SiteRpc,
    pub(super) faults: Arc<Faults>,
}

#[async_trait::async_trait]
impl SiteBackend for FaultyBackend {
    async fn secret_of(&self, access_key: &str, perm: Perm) -> Option<String> {
        self.inner.secret_of(access_key, perm).await
    }
    async fn info(&self, request: pb::Empty) -> Result<pb::InfoReply, Status> {
        self.faults.gate("info").await?;
        self.inner.info(request).await
    }
    async fn join(&self, request: pb::JoinRequest) -> Result<(), Status> {
        self.faults.gate("join").await?;
        self.inner.join(request).await
    }
    async fn edit_peer(&self, request: pb::PeerInfo) -> Result<(), Status> {
        self.faults.gate("edit_peer").await?;
        self.inner.edit_peer(request).await
    }
    async fn remove_peer(&self, request: pb::RemoveRequest) -> Result<(), Status> {
        self.faults.gate("remove_peer").await?;
        self.inner.remove_peer(request).await
    }
    async fn edit_state(&self, request: pb::StateRequest) -> Result<(), Status> {
        self.faults.gate("edit_state").await?;
        self.inner.edit_state(request).await
    }
    async fn meta_info(&self, request: pb::MetaInfoRequest) -> Result<pb::Document, Status> {
        self.faults.gate("meta_info").await?;
        self.inner.meta_info(request).await
    }
    async fn replicate_iam_item(&self, doc: pb::Document) -> Result<(), Status> {
        self.faults.gate("replicate_iam_item").await?;
        self.inner.replicate_iam_item(doc).await
    }
    async fn iam_revisions(&self, request: pb::IamRevisionsRequest) -> Result<pb::IamRevisionsReply, Status> {
        self.faults.gate("iam_revisions").await?;
        self.inner.iam_revisions(request).await
    }
    async fn bucket_op(&self, request: pb::BucketOpRequest) -> Result<(), Status> {
        self.faults.gate("bucket_op").await?;
        self.inner.bucket_op(request).await
    }
    async fn replicate_bucket_meta(&self, doc: pb::Document) -> Result<(), Status> {
        self.faults.gate("replicate_bucket_meta").await?;
        self.inner.replicate_bucket_meta(doc).await
    }
    async fn idp_settings(&self, request: pb::Empty) -> Result<pb::Document, Status> {
        self.faults.gate("idp_settings").await?;
        self.inner.idp_settings(request).await
    }
    async fn net_perf(&self, request: pb::NetPerfRequest) -> Result<pb::NetPerfReply, Status> {
        self.faults.gate("net_perf").await?;
        self.inner.net_perf(request).await
    }
    async fn dev_null(&self, body: tonic::Streaming<pb::Chunk>) -> Result<(), Status> {
        self.faults.gate("dev_null").await?;
        self.inner.dev_null(body).await
    }
}
