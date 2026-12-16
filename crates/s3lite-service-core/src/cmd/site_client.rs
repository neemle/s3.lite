//! The client of the site-to-site RPC of site replication (`s3lite-sitepb`): one peer, the typed calls, and the conversions
//! between the replication structs of `admin_types` and the messages of the RPC (used by the server side as well).
use super::*;
use crate::admin_types;
use crate::prelude::*;
use s3lite_sitepb::{self as sitepb, pb};
use s3lite_time::Timestamp;
use std::time::Duration;

#[cfg(test)]
#[path = "site_client_tests.rs"]
mod site_client_tests;

/// The RPC client of one peer site.
#[derive(Clone)]
pub struct SiteClient<T = sitepb::Signed<tonic::transport::Channel>> {
    rpc: pb::site_client::SiteClient<T>,
    endpoint: String,
}

/// The error of a failed call: the message of the status and the transport errors behind it.
pub fn rpc_err(status: tonic::Status) -> anyhow::Error {
    let mut msg = status.message().to_string();
    let mut source = std::error::Error::source(&status);
    while let Some(err) = source {
        msg = format!("{msg}: {err}");
        source = err.source();
    }
    anyhow!(msg)
}

/// What a call returns: the content of the reply or the error of the status.
fn done<T>(reply: std::result::Result<tonic::Response<T>, tonic::Status>) -> Result<T> {
    reply.map(tonic::Response::into_inner).map_err(rpc_err)
}

// (the documents of the site protocol are plain data: they always serialize)
fn document<T: serde::Serialize>(item: &T) -> pb::Document {
    pb::Document { json: serde_json::to_vec(item).unwrap_or_default().into() }
}

impl SiteClient {
    #[doc(hidden)]
    pub fn from_rpc(rpc: sitepb::Rpc, endpoint: String) -> Self {
        Self { rpc, endpoint }
    }

    /// A client of the peer at `scheme://host_port` (http or https) that calls as the account `access_key`.
    pub fn dial(deps: SrDeps, scheme: &str, host_port: &str, access_key: &str, secret_key: &str) -> Result<SiteClient> {
        let secure = scheme == "https";
        let tls = secure.then(|| site_tls_config(deps.app.host_ports()));
        let rpc = sitepb::dial(host_port, secure, tls, access_key, secret_key)?;
        Ok(SiteClient { rpc, endpoint: format!("{scheme}://{host_port}") })
    }
}

impl<T> SiteClient<T>
where
    T: tonic::client::GrpcService<tonic::body::Body> + Clone,
    T::Error: Into<tonic::codegen::StdError>,
    T::ResponseBody: tonic::codegen::Body<Data = Bytes> + Send + 'static,
    <T::ResponseBody as tonic::codegen::Body>::Error: Into<tonic::codegen::StdError> + Send,
{
    /// The endpoint of the peer (`https://site2.example.com:9000`).
    pub fn endpoint(&self) -> &str {
        &self.endpoint
    }

    /// The deployment id of the peer: the check that the endpoint is the site it is said to be.
    pub async fn info(&self) -> Result<pb::InfoReply> {
        done(self.rpc.clone().info(pb::Empty {}).await)
    }

    pub async fn join(&self, request: &admin_types::SRPeerJoinReq) -> Result<()> {
        done(self.rpc.clone().join(join_to_pb(request)).await).map(drop)
    }

    /// Bucket operations; for make-with-versioning the bucket options (`lockEnabled`, `versioningEnabled`, `forceCreate`,
    /// `createdAt`) are in `opts`.
    pub async fn bucket_ops(&self, bucket: &str, op: admin_types::BktOp, options: Option<&HashMap<String, String>>) -> Result<()> {
        done(self.rpc.clone().bucket_op(bucket_op_to_pb(bucket, &op, options)).await).map(drop)
    }

    pub async fn replicate_bucket_meta(&self, item: admin_types::SRBucketMeta) -> Result<()> {
        done(self.rpc.clone().replicate_bucket_meta(document(&item)).await).map(drop)
    }

    pub async fn idp_settings(&self) -> Result<admin_types::IDPSettings> {
        done(self.rpc.clone().idp_settings(pb::Empty {}).await).and_then(|doc| serde_json::from_slice(&doc.json).map_err(Into::into))
    }

    pub async fn edit_peer(&self, peer: &admin_types::PeerInfo) -> Result<()> {
        done(self.rpc.clone().edit_peer(peer_info_to_pb(peer)).await).map(drop)
    }

    pub async fn edit_state(&self, state: &admin_types::SRStateEditReq) -> Result<()> {
        let request = pb::StateRequest { peers: peers_to_pb(&state.peers), updated_at: Some(time_to_pb(&state.updated_at)) };
        done(self.rpc.clone().edit_state(request).await).map(drop)
    }

    pub async fn remove_peer(&self, request: &admin_types::SRRemoveReq) -> Result<()> {
        let request = pb::RemoveRequest { requesting_deployment_id: request.requesting_dep_id.clone(), site_names: request.site_names.clone(), remove_all: request.remove_all };
        done(self.rpc.clone().remove_peer(request).await).map(drop)
    }

    /// The metadata the peer holds.
    pub async fn meta_info(&self, options: &admin_types::SRStatusOptions) -> Result<admin_types::SRInfo> {
        done(self.rpc.clone().meta_info(status_opts_to_pb(options)).await).and_then(|doc| serde_json::from_slice(&doc.json).map_err(Into::into))
    }

    /// The IAM revision protocol: the status of the peer and, with a batch, the application of its items. The reply carries
    /// the status and the errors of the items.
    pub async fn iam_revisions(&self, batch: Option<&IamRevisionBatch>) -> Result<pb::IamRevisionsReply> {
        let batch_json = batch.map(|batch| serde_json::to_vec(batch).unwrap_or_default()).unwrap_or_default().into();
        done(self.rpc.clone().iam_revisions(pb::IamRevisionsRequest { batch_json }).await)
    }

    /// The peer's own site speed test for `duration`.
    pub async fn net_perf(&self, duration: Duration) -> Result<admin_types::SiteNetPerfNodeResult> {
        let mut req = tonic::Request::new(pb::NetPerfRequest { duration_nanos: i64::try_from(duration.as_nanos()).unwrap_or(i64::MAX) });
        req.set_timeout(duration + Duration::from_secs(10));
        let r = done(self.rpc.clone().net_perf(req).await)?;
        Ok(admin_types::SiteNetPerfNodeResult {
            endpoint: self.endpoint.clone(),
            tx: r.tx,
            tx_total_duration: Duration::from_nanos(r.tx_total_duration_nanos.max(0) as u64),
            rx: r.rx,
            rx_total_duration: Duration::from_nanos(r.rx_total_duration_nanos.max(0) as u64),
            total_conn: r.total_conn,
            error: r.error,
        })
    }

    /// Streams `chunks` to the peer, which counts and discards them; returns when the stream ended or the call failed.
    pub async fn dev_null(&self, chunks: impl futures::Stream<Item = pb::Chunk> + Send + 'static) -> Result<()> {
        done(self.rpc.clone().dev_null(chunks).await).map(drop)
    }
}

/// The TLS configuration the site calls use: the root certificates of the server (as the grid), no client certificate.
fn site_tls_config(rt: HostPorts<'_>) -> Arc<rustls::ClientConfig> {
    let mut roots = rustls::RootCertStore::empty();
    if let Some(cas) = rt.tls.root_cas().clone() {
        for der in cas.iter() {
            let _ = roots.add(rustls::pki_types::CertificateDer::from(der.clone()));
        }
    }
    Arc::new(crate::internal::http::roots_client_config(roots))
}

pub fn time_to_pb(t: &Timestamp) -> pb::Time {
    pb::Time { seconds: t.unix(), nanos: t.timestamp_subsec_nanos() }
}

pub fn time_from_pb(t: Option<pb::Time>) -> Timestamp {
    t.map_or_else(Timestamp::default, |t| Timestamp::from_secs_nanos(t.seconds, i64::from(t.nanos)))
}

pub fn peer_info_to_pb(p: &admin_types::PeerInfo) -> pb::PeerInfo {
    pb::PeerInfo {
        endpoint: p.endpoint.clone(),
        name: p.name.clone(),
        deployment_id: p.deployment_id.clone(),
        sync: p.sync_state.as_str().to_string(),
        default_bandwidth: Some(pb::BucketBandwidth { limit_per_bucket: p.default_bandwidth.limit, is_set: p.default_bandwidth.is_set, updated_at: Some(time_to_pb(&p.default_bandwidth.updated_at)) }),
        replicate_ilm_expiry: p.replicate_ilm_expiry,
    }
}

pub fn peer_info_from_pb(p: pb::PeerInfo) -> admin_types::PeerInfo {
    let bw = p.default_bandwidth.unwrap_or_default();
    admin_types::PeerInfo {
        endpoint: p.endpoint,
        name: p.name,
        deployment_id: p.deployment_id,
        sync_state: admin_types::SyncStatus::from(p.sync),
        default_bandwidth: admin_types::BucketBandwidth { limit: bw.limit_per_bucket, is_set: bw.is_set, updated_at: time_from_pb(bw.updated_at) },
        replicate_ilm_expiry: p.replicate_ilm_expiry,
    }
}

pub fn peers_to_pb(peers: &HashMap<String, admin_types::PeerInfo>) -> HashMap<String, pb::PeerInfo> {
    peers.iter().map(|(id, p)| (id.clone(), peer_info_to_pb(p))).collect()
}

pub fn peers_from_pb(peers: HashMap<String, pb::PeerInfo>) -> HashMap<String, admin_types::PeerInfo> {
    peers.into_iter().map(|(id, p)| (id, peer_info_from_pb(p))).collect()
}

pub fn join_to_pb(r: &admin_types::SRPeerJoinReq) -> pb::JoinRequest {
    pb::JoinRequest {
        svc_acct_access_key: r.svc_acct_access_key.clone(),
        svc_acct_secret_key: r.svc_acct_secret_key.clone(),
        svc_acct_parent: r.svc_acct_parent.clone(),
        peers: peers_to_pb(&r.peers),
        updated_at: Some(time_to_pb(&r.updated_at)),
    }
}

pub fn join_from_pb(r: pb::JoinRequest) -> admin_types::SRPeerJoinReq {
    admin_types::SRPeerJoinReq {
        svc_acct_access_key: r.svc_acct_access_key,
        svc_acct_secret_key: r.svc_acct_secret_key,
        svc_acct_parent: r.svc_acct_parent,
        peers: peers_from_pb(r.peers),
        updated_at: time_from_pb(r.updated_at),
    }
}

pub fn status_opts_to_pb(o: &admin_types::SRStatusOptions) -> pb::MetaInfoRequest {
    pb::MetaInfoRequest {
        buckets: o.buckets,
        policies: o.policies,
        users: o.users,
        groups: o.groups,
        metrics: o.metrics,
        peer_state: o.peer_state,
        ilm_expiry_rules: o.ilm_expiry_rules,
        show_deleted: o.show_deleted,
        entity: o.entity.as_str().to_string(),
        entity_value: o.entity_value.clone(),
    }
}

pub fn status_opts_from_pb(o: pb::MetaInfoRequest) -> admin_types::SRStatusOptions {
    admin_types::SRStatusOptions {
        buckets: o.buckets,
        policies: o.policies,
        users: o.users,
        groups: o.groups,
        metrics: o.metrics,
        peer_state: o.peer_state,
        ilm_expiry_rules: o.ilm_expiry_rules,
        show_deleted: o.show_deleted,
        entity: admin_types::SREntityType::from(o.entity),
        entity_value: o.entity_value,
    }
}

fn bucket_op_to_pb(bucket: &str, op: &admin_types::BktOp, options: Option<&HashMap<String, String>>) -> pb::BucketOpRequest {
    let get = |key: &str| options.and_then(|o| o.get(key));
    let flag = |key: &str| get(key).is_some_and(|v| v == "true");
    let time = |key: &str| get(key).and_then(|v| Timestamp::parse_rfc3339(v.trim()).ok()).map(|t| time_to_pb(&t));
    pb::BucketOpRequest {
        bucket: bucket.to_string(),
        operation: op.as_str().to_string(),
        lock_enabled: flag("lockEnabled"),
        versioning_enabled: flag("versioningEnabled"),
        force_create: flag("forceCreate"),
        created_at: time("createdAt"),
        scope: get("scope").cloned().unwrap_or_default(),
        target_created_at: time("targetCreatedAt"),
        deleted_at: time("deletedAt"),
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod site_client_calls_tests;
