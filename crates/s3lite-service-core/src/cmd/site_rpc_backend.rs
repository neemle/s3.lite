//! The backend of the site-to-site RPC (`s3lite-sitepb`): what this site does when a peer calls it. The inbound surface that
//! serves it is the admin router of `s3lite-api`; the calls themselves dispatch to the site replication system and the IAM
//! revision protocol of this crate (`site_peer`).
use anyhow::{Error, anyhow};
use async_trait::async_trait;
use crate::cmd::app_state::AppState;
use crate::cmd::globals::GLOBAL_NET_PERF_MIN_DURATION;
use crate::cmd::hub_ports::{
    SitePeerReplicationOperations, SitePeerRpcOperations, SiteReplicationDiagnostics,
    SiteReplicationHandle,
};
use crate::cmd::logging::admin_log_if;
use crate::cmd::lowered::{site_netperf, to_admin_api_err};
use crate::cmd::site_client::{join_from_pb, peer_info_from_pb, peers_from_pb, status_opts_from_pb, time_from_pb};
use crate::cmd::site_peer::{peer_iam_revisions, site_caller_secret};
use crate::cmd::site_replication_types::err_sr_invalid_request;
use s3lite_config::internal::config::api;
use s3lite_host_ports::host::HostPorts;
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use s3lite_ports::ports::object::ObjectLayer;
use std::sync::Arc;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use crate::admin_types;
use crate::pkg::policy;
use s3lite_ctx::Ctx;
use s3lite_sitepb::{Perm, SiteBackend, pb};
use std::time::Duration;
use tonic::{Code, Status};

/// A call result: the content of the reply or its status.
type Reply<T> = std::result::Result<T, Status>;

/// The backend of the service: the site replication system of the process.
pub struct SiteRpc {
    pub app: &'static AppState,

    pub host: HostPorts<'static>,
}

/// The admin action a call needs, the action the admin API checked for the same operation before.
pub fn action_of(perm: Perm) -> policy::AdminAction {
    match perm {
        Perm::ServerInfo => policy::SERVER_INFO_ADMIN_ACTION,
        Perm::Add => policy::SITE_REPLICATION_ADD_ACTION,
        Perm::Operation => policy::SITE_REPLICATION_OPERATION_ACTION,
        Perm::Remove => policy::SITE_REPLICATION_REMOVE_ACTION,
        Perm::Info => policy::SITE_REPLICATION_INFO_ACTION,
    }
}

/// The status of an error reply: the class of its admin API error and its description.
pub fn status_of(err: &Error) -> Status {
    let api = to_admin_api_err(&Ctx::background(), err);
    let code = match api.http_status_code {
        400 => Code::InvalidArgument,
        401 | 403 => Code::PermissionDenied,
        404 => Code::NotFound,
        409 | 412 => Code::FailedPrecondition,
        429 | 503 => Code::Unavailable,
        501 => Code::Unimplemented,
        _ => Code::Internal,
    };
    Status::new(code, api.description)
}

/// The status of a failed call, which is logged as well.
fn failed(err: Error) -> Status {
    admin_log_if(&GLOBAL_CONTEXT, &err, &[]);
    status_of(&err)
}

fn invalid(err: impl Into<Error>) -> Status {
    status_of(&err_sr_invalid_request(err))
}

fn document<T: serde::Serialize>(item: &T) -> Reply<pb::Document> {
    Ok(pb::Document { json: serde_json::to_vec(item).map_err(|error| failed(error.into()))?.into() })
}

impl SiteRpc {
    fn sys(&self) -> &dyn SiteReplicationHandle {
        &**self.app.repl.site_replication_sys
    }

    fn object_layer(&self) -> Reply<Arc<dyn ObjectLayer>> {
        self.app.infra.object_layer().ok_or_else(|| Status::unavailable("the server is not initialized"))
    }
}

#[async_trait::async_trait]
impl SiteBackend for SiteRpc {
    async fn secret_of(&self, access_key: &str, perm: Perm) -> Option<String> {
        site_caller_secret(self.app, access_key, action_of(perm)).await
    }

    async fn info(&self, _: pb::Empty) -> Reply<pb::InfoReply> {
        Ok(pb::InfoReply { deployment_id: self.host.node.deployment_id() })
    }

    async fn join(&self, request: pb::JoinRequest) -> Reply<()> {
        self.sys().peer_join_req(&self.app.repl, join_from_pb(request)).await.map_err(failed)
    }

    async fn edit_peer(&self, request: pb::PeerInfo) -> Reply<()> {
        self.sys().peer_edit_req(peer_info_from_pb(request)).await.map_err(failed)
    }

    async fn remove_peer(&self, request: pb::RemoveRequest) -> Reply<()> {
        let request = admin_types::SRRemoveReq { requesting_dep_id: request.requesting_deployment_id, site_names: request.site_names, remove_all: request.remove_all };
        self.sys().internal_remove_req(&self.app.repl, &self.object_layer()?, request).await.map_err(failed)
    }

    async fn edit_state(&self, request: pb::StateRequest) -> Reply<()> {
        let state = admin_types::SRStateEditReq { peers: peers_from_pb(request.peers), updated_at: time_from_pb(request.updated_at) };
        self.sys().peer_state_edit_req(state).await.map_err(failed)
    }

    async fn meta_info(&self, request: pb::MetaInfoRequest) -> Reply<pb::Document> {
        let info = self.sys().site_replication_meta_info(&self.app.repl, &self.object_layer()?, status_opts_from_pb(request)).await.map_err(failed)?;
        document(&info)
    }

    async fn replicate_iam_item(&self, doc: pb::Document) -> Reply<()> {
        let item: admin_types::SRIAMItem = serde_json::from_slice(&doc.json).map_err(invalid)?;
        self.sys().peer_replicate_iam_item(item).await.map_err(failed)
    }

    async fn iam_revisions(&self, request: pb::IamRevisionsRequest) -> Reply<pb::IamRevisionsReply> {
        peer_iam_revisions(self.app, &GLOBAL_CONTEXT, &request.batch_json).await.map_err(failed)
    }

    async fn bucket_op(&self, request: pb::BucketOpRequest) -> Reply<()> {
        self.sys().peer_bucket_op(&self.object_layer()?, &request).await.map_err(failed)
    }

    async fn replicate_bucket_meta(&self, doc: pb::Document) -> Reply<()> {
        let item: admin_types::SRBucketMeta = serde_json::from_slice(&doc.json).map_err(invalid)?;
        self.sys().peer_replicate_bucket_item(item).await.map_err(failed)
    }

    async fn idp_settings(&self, _: pb::Empty) -> Reply<pb::Document> {
        document(&self.sys().get_idp_settings().await)
    }

    async fn net_perf(&self, request: pb::NetPerfRequest) -> Reply<pb::NetPerfReply> {
        let duration = Duration::from_nanos(u64::try_from(request.duration_nanos).unwrap_or(0)).max(GLOBAL_NET_PERF_MIN_DURATION);
        let report = site_netperf(self.app, &GLOBAL_CONTEXT, duration).await;
        let nanos = |duration: Duration| i64::try_from(duration.as_nanos()).unwrap_or(i64::MAX);
        Ok(pb::NetPerfReply { tx: report.tx, tx_total_duration_nanos: nanos(report.tx_total_duration), rx: report.rx, rx_total_duration_nanos: nanos(report.rx_total_duration), total_conn: report.total_conn, error: report.error })
    }

    async fn dev_null(&self, mut body: tonic::Streaming<pb::Chunk>) -> Reply<()> {
        let receiver = &self.app.infra.site_net_perf_rx;
        receiver.open_connection();
        let _disconnect = scopeguard::guard((), |()| receiver.disconnect());
        let connected = std::time::Instant::now();
        loop {
            match body.message().await {
                Ok(Some(chunk)) => {
                    receiver.rx.fetch_add(chunk.data.len() as u64, std::sync::atomic::Ordering::SeqCst);
                }
                Ok(None) => return Ok(()),
                Err(status) => {
                    // A disconnection before the minimum duration of the test (with a margin of a second) means the network is
                    // not stable; logging it helps debugging network issues.
                    if connected.elapsed() < GLOBAL_NET_PERF_MIN_DURATION.saturating_sub(Duration::from_secs(1)) {
                        admin_log_if(&GLOBAL_CONTEXT, &anyhow!("{}", status.message()), &[]);
                    }
                    return Err(status);
                }
            }
        }
    }
}
