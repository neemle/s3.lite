//! The server side of the site-to-site RPC of site replication (`s3lite-sitepb`): what this site does when a peer calls it.
//! The service is mounted on the admin router, so it shares the listener (HTTP/2 over TLS, or h2c on a plain listener) and the
//! surface of the admin API; its paths start with `s3lite_sitepb::SERVICE_PREFIX`.
use super::super::*;
use crate::admin_types;
use crate::pkg::policy;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use std::time::Duration;
use s3lite_sitepb::{Perm, SiteBackend, pb};
use tonic::{Code, Status};

/// A call result: the content of the reply or its status.
type Reply<T> = std::result::Result<T, Status>;

/// The router of the service: one wildcard route to the tonic routes (they answer the unknown methods themselves).
pub fn siteRpcRoutes(app: &'static AppState) -> axum::Router {
    let path = format!("{}{{*method}}", s3lite_sitepb::SERVICE_PREFIX);
    axum::Router::new().route_service(&path, s3lite_sitepb::routes(SiteRpc { app }))
}

/// The backend of the service: the site replication system of the process.
pub struct SiteRpc {
    app: &'static AppState,
}

/// The admin action a call needs, the action the admin API checked for the same operation before.
pub fn actionOf(perm: Perm) -> policy::AdminAction {
    match perm {
        Perm::ServerInfo => policy::ServerInfoAdminAction,
        Perm::Add => policy::SiteReplicationAddAction,
        Perm::Operation => policy::SiteReplicationOperationAction,
        Perm::Remove => policy::SiteReplicationRemoveAction,
        Perm::Info => policy::SiteReplicationInfoAction,
    }
}

/// The status of an error reply: the class of its admin API error and its description.
pub fn statusOf(err: &Error) -> Status {
    let api = toAdminAPIErr(&Ctx::background(), err);
    let code = match api.HTTPStatusCode {
        400 => Code::InvalidArgument,
        401 | 403 => Code::PermissionDenied,
        404 => Code::NotFound,
        409 | 412 => Code::FailedPrecondition,
        429 | 503 => Code::Unavailable,
        501 => Code::Unimplemented,
        _ => Code::Internal,
    };
    Status::new(code, api.Description)
}

/// The status of a failed call, which is logged as well.
fn failed(err: Error) -> Status {
    adminLogIf(&GlobalContext, &err, &[]);
    statusOf(&err)
}

fn invalid(err: impl Into<Error>) -> Status {
    statusOf(&errSRInvalidRequest(err))
}

fn document<T: serde::Serialize>(item: &T) -> Reply<pb::Document> {
    Ok(pb::Document { json: serde_json::to_vec(item).map_err(|err| failed(err.into()))?.into() })
}

impl SiteRpc {
    fn sys(&self) -> &SiteReplicationSys {
        &self.app.repl.site_replication_sys
    }

    fn objectLayer(&self) -> Reply<Arc<dyn ObjectLayer>> {
        self.app.infra.object_layer().ok_or_else(|| Status::unavailable("the server is not initialized"))
    }
}

#[async_trait::async_trait]
impl SiteBackend for SiteRpc {
    async fn secret_of(&self, access_key: &str, perm: Perm) -> Option<String> {
        siteCallerSecret(self.app, access_key, actionOf(perm)).await
    }

    async fn info(&self, _: pb::Empty) -> Reply<pb::InfoReply> {
        Ok(pb::InfoReply { deployment_id: self.app.rt.deployment_id() })
    }

    async fn join(&self, req: pb::JoinRequest) -> Reply<()> {
        self.sys().PeerJoinReq(&self.app.repl, joinFromPb(req)).await.map_err(failed)
    }

    async fn edit_peer(&self, req: pb::PeerInfo) -> Reply<()> {
        self.sys().PeerEditReq(peerInfoFromPb(req)).await.map_err(failed)
    }

    async fn remove_peer(&self, req: pb::RemoveRequest) -> Reply<()> {
        let req = admin_types::SRRemoveReq { RequestingDepID: req.requesting_deployment_id, SiteNames: req.site_names, RemoveAll: req.remove_all };
        self.sys().InternalRemoveReq(&self.app.repl, &self.objectLayer()?, req).await.map_err(failed)
    }

    async fn edit_state(&self, req: pb::StateRequest) -> Reply<()> {
        let state = admin_types::SRStateEditReq { Peers: peersFromPb(req.peers), UpdatedAt: timeFromPb(req.updated_at) };
        self.sys().PeerStateEditReq(state).await.map_err(failed)
    }

    async fn meta_info(&self, req: pb::MetaInfoRequest) -> Reply<pb::Document> {
        let info = self.sys().SiteReplicationMetaInfo(&self.app.repl, &self.objectLayer()?, statusOptsFromPb(req)).await.map_err(failed)?;
        document(&info)
    }

    async fn replicate_iam_item(&self, doc: pb::Document) -> Reply<()> {
        let item: admin_types::SRIAMItem = serde_json::from_slice(&doc.json).map_err(invalid)?;
        self.sys().peerReplicateIAMItem(item).await.map_err(failed)
    }

    async fn iam_revisions(&self, req: pb::IamRevisionsRequest) -> Reply<pb::IamRevisionsReply> {
        peerIAMRevisions(self.app, &GlobalContext, &req.batch_json).await.map_err(failed)
    }

    async fn bucket_op(&self, req: pb::BucketOpRequest) -> Reply<()> {
        self.sys().peerBucketOp(&self.objectLayer()?, &req).await.map_err(failed)
    }

    async fn replicate_bucket_meta(&self, doc: pb::Document) -> Reply<()> {
        let item: admin_types::SRBucketMeta = serde_json::from_slice(&doc.json).map_err(invalid)?;
        self.sys().peerReplicateBucketItem(item).await.map_err(failed)
    }

    async fn idp_settings(&self, _: pb::Empty) -> Reply<pb::Document> {
        document(&self.sys().GetIDPSettings().await)
    }

    async fn net_perf(&self, req: pb::NetPerfRequest) -> Reply<pb::NetPerfReply> {
        let duration = Duration::from_nanos(u64::try_from(req.duration_nanos).unwrap_or(0)).max(globalNetPerfMinDuration);
        let r = siteNetperf(self.app, &GlobalContext, duration).await;
        let nanos = |d: Duration| i64::try_from(d.as_nanos()).unwrap_or(i64::MAX);
        Ok(pb::NetPerfReply { tx: r.TX, tx_total_duration_nanos: nanos(r.TXTotalDuration), rx: r.RX, rx_total_duration_nanos: nanos(r.RXTotalDuration), total_conn: r.TotalConn, error: r.Error })
    }

    async fn dev_null(&self, mut body: tonic::Streaming<pb::Chunk>) -> Reply<()> {
        let rx = &self.app.infra.site_net_perf_rx;
        rx.Connect();
        let _disconnect = scopeguard::guard((), |()| rx.Disconnect());
        let connected = std::time::Instant::now();
        loop {
            match body.message().await {
                Ok(Some(chunk)) => {
                    rx.RX.fetch_add(chunk.data.len() as u64, std::sync::atomic::Ordering::SeqCst);
                }
                Ok(None) => return Ok(()),
                Err(status) => {
                    // A disconnection before the minimum duration of the test (with a margin of a second) means the network is
                    // not stable; logging it helps debugging network issues.
                    if connected.elapsed() < globalNetPerfMinDuration.saturating_sub(Duration::from_secs(1)) {
                        adminLogIf(&GlobalContext, &anyhow!("{}", status.message()), &[]);
                    }
                    return Err(status);
                }
            }
        }
    }
}
