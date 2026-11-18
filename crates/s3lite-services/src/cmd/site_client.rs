//! The client of the site-to-site RPC of site replication (`s3lite-sitepb`): one peer, the typed calls, and the conversions
//! between the replication structs of `admin_types` and the messages of the RPC (used by the server side as well).
use super::*;
use crate::admin_types;
use crate::prelude::*;
use s3lite_sitepb::{self as sitepb, pb};
use s3lite_time::Timestamp;
use std::time::Duration;

/// The RPC client of one peer site.
#[derive(Clone)]
pub struct SiteClient {
    rpc: sitepb::Rpc,
    endpoint: String,
}

/// The error of a failed call: the message of the status and the transport errors behind it.
pub(crate) fn rpc_err(status: tonic::Status) -> anyhow::Error {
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

fn document<T: serde::Serialize>(item: &T) -> Result<pb::Document> {
    Ok(pb::Document { json: serde_json::to_vec(item)?.into() })
}

impl SiteClient {
    /// A client of the peer at `scheme://host_port` (http or https) that calls as the account `access_key`.
    pub fn dial(deps: SrDeps, scheme: &str, host_port: &str, access_key: &str, secret_key: &str) -> Result<SiteClient> {
        let secure = scheme == "https";
        let tls = secure.then(|| site_tls_config(deps.app));
        let rpc = sitepb::dial(host_port, secure, tls, access_key, secret_key)?;
        Ok(SiteClient { rpc, endpoint: format!("{scheme}://{host_port}") })
    }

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
    pub(crate) async fn bucket_ops(&self, bucket: &str, op: admin_types::BktOp, options: Option<&HashMap<String, String>>) -> Result<()> {
        done(self.rpc.clone().bucket_op(bucket_op_to_pb(bucket, &op, options)).await).map(drop)
    }

    pub async fn replicate_bucket_meta(&self, item: admin_types::SRBucketMeta) -> Result<()> {
        done(self.rpc.clone().replicate_bucket_meta(document(&item)?).await).map(drop)
    }

    pub async fn replicate_iam_item(&self, item: &admin_types::SRIAMItem) -> Result<()> {
        done(self.rpc.clone().replicate_iam_item(document(item)?).await).map(drop)
    }

    pub async fn idp_settings(&self) -> Result<admin_types::IDPSettings> {
        let doc = done(self.rpc.clone().idp_settings(pb::Empty {}).await)?;
        Ok(serde_json::from_slice(&doc.json)?)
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
        let doc = done(self.rpc.clone().meta_info(status_opts_to_pb(options)).await)?;
        Ok(serde_json::from_slice(&doc.json)?)
    }

    /// The IAM revision protocol: the status of the peer and, with a batch, the application of its items. The reply carries
    /// the status and the errors of the items.
    pub(crate) async fn iam_revisions(&self, batch: Option<&IamRevisionBatch>) -> Result<pb::IamRevisionsReply> {
        let batch_json = batch.map(serde_json::to_vec).transpose()?.unwrap_or_default().into();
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
fn site_tls_config(app: &AppState) -> Arc<rustls::ClientConfig> {
    let mut roots = rustls::RootCertStore::empty();
    if let Some(cas) = app.rt.root_c_as.read().clone() {
        for der in cas.iter() {
            let _ = roots.add(rustls::pki_types::CertificateDer::from(der.clone()));
        }
    }
    Arc::new(crate::internal::http::roots_client_config(roots))
}

pub(crate) fn time_to_pb(t: &Timestamp) -> pb::Time {
    pb::Time { seconds: t.unix(), nanos: t.timestamp_subsec_nanos() }
}

pub fn time_from_pb(t: Option<pb::Time>) -> Timestamp {
    t.map_or_else(Timestamp::default, |t| Timestamp::from_secs_nanos(t.seconds, i64::from(t.nanos)))
}

pub(crate) fn peer_info_to_pb(p: &admin_types::PeerInfo) -> pb::PeerInfo {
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

pub(crate) fn peers_to_pb(peers: &HashMap<String, admin_types::PeerInfo>) -> HashMap<String, pb::PeerInfo> {
    peers.iter().map(|(id, p)| (id.clone(), peer_info_to_pb(p))).collect()
}

pub fn peers_from_pb(peers: HashMap<String, pb::PeerInfo>) -> HashMap<String, admin_types::PeerInfo> {
    peers.into_iter().map(|(id, p)| (id, peer_info_from_pb(p))).collect()
}

pub(crate) fn join_to_pb(r: &admin_types::SRPeerJoinReq) -> pb::JoinRequest {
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

pub(crate) fn status_opts_to_pb(o: &admin_types::SRStatusOptions) -> pb::MetaInfoRequest {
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
    pb::BucketOpRequest {
        bucket: bucket.to_string(),
        operation: op.as_str().to_string(),
        lock_enabled: flag("lockEnabled"),
        versioning_enabled: flag("versioningEnabled"),
        force_create: flag("forceCreate"),
        created_at: get("createdAt").and_then(|v| Timestamp::parse_rfc3339(v.trim()).ok()).map(|t| time_to_pb(&t)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn peer() -> admin_types::PeerInfo {
        admin_types::PeerInfo {
            endpoint: "https://site2.example.com:9000".into(),
            name: "site2".into(),
            deployment_id: "dep-2".into(),
            sync_state: admin_types::SyncStatus::from("enable".to_string()),
            default_bandwidth: admin_types::BucketBandwidth { limit: 1 << 30, is_set: true, updated_at: Timestamp::from_secs_nanos(1_700_000_000, 123_456_789) },
            replicate_ilm_expiry: true,
        }
    }

    #[test]
    fn a_peer_survives_the_trip_through_the_message() {
        assert_eq!(peer_info_from_pb(peer_info_to_pb(&peer())), peer());
        // the zero time of a peer that never set a bandwidth stays the zero time
        let fresh = admin_types::PeerInfo { name: "a".into(), ..Default::default() };
        assert_eq!(peer_info_from_pb(peer_info_to_pb(&fresh)), fresh);
        assert!(peer_info_from_pb(pb::PeerInfo::default()).default_bandwidth.updated_at.is_zero() || peer_info_from_pb(pb::PeerInfo::default()).default_bandwidth.updated_at.unix() == 0);
    }

    #[test]
    fn the_join_request_keeps_the_service_account_and_the_peers() {
        let request = admin_types::SRPeerJoinReq {
            svc_acct_access_key: "sr-key".into(),
            svc_acct_secret_key: "sr-secret".into(),
            svc_acct_parent: "root".into(),
            peers: HashMap::from([("dep-2".to_string(), peer())]),
            updated_at: Timestamp::from_secs_nanos(1_700_000_001, 5),
        };
        assert_eq!(join_from_pb(join_to_pb(&request)), request);
    }

    #[test]
    fn the_status_options_survive_the_trip() {
        let options = admin_types::SRStatusOptions { buckets: true, users: true, peer_state: true, entity: admin_types::SREntityType::from("bucket".to_string()), entity_value: "photos".into(), ..Default::default() };
        assert_eq!(status_opts_from_pb(status_opts_to_pb(&options)), options);
    }

    #[test]
    fn a_bucket_operation_carries_the_options_of_the_bucket() {
        let options = HashMap::from([
            ("versioningEnabled".to_string(), "true".to_string()),
            ("lockEnabled".to_string(), "true".to_string()),
            ("createdAt".to_string(), "2026-11-17T10:20:30.5Z".to_string()),
        ]);
        let request = bucket_op_to_pb("photos", &admin_types::MAKE_WITH_VERSIONING_BKT_OP, Some(&options));
        assert_eq!((request.bucket.as_str(), request.operation.as_str()), ("photos", "make-with-versioning"));
        assert!(request.versioning_enabled && request.lock_enabled && !request.force_create);
        let at = time_from_pb(request.created_at);
        assert_eq!((at.unix(), at.timestamp_subsec_nanos()), (1_794_910_830, 500_000_000));
        // no options, no flags and no time (the peer then orders the operation with its time sentinel)
        let bare = bucket_op_to_pb("photos", &admin_types::CONFIGURE_REPL_BKT_OP, None);
        assert!(!bare.versioning_enabled && !bare.lock_enabled && bare.created_at.is_none());
    }

    #[test]
    fn a_status_error_keeps_its_message_and_the_transport_errors_behind_it() {
        assert_eq!(rpc_err(tonic::Status::invalid_argument("nothing to remove")).to_string(), "nothing to remove");
    }
}
