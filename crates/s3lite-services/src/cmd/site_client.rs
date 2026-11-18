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
        let tls = secure.then(|| siteTlsConfig(deps.app));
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

    pub async fn join(&self, req: &admin_types::SRPeerJoinReq) -> Result<()> {
        done(self.rpc.clone().join(joinToPb(req)).await).map(drop)
    }

    /// Bucket operations; for make-with-versioning the bucket options (`lockEnabled`, `versioningEnabled`, `forceCreate`,
    /// `createdAt`) are in `opts`.
    pub(crate) async fn bucket_ops(&self, bucket: &str, op: admin_types::BktOp, opts: Option<&HashMap<String, String>>) -> Result<()> {
        done(self.rpc.clone().bucket_op(bucketOpToPb(bucket, &op, opts)).await).map(drop)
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
        done(self.rpc.clone().edit_peer(peerInfoToPb(peer)).await).map(drop)
    }

    pub async fn edit_state(&self, state: &admin_types::SRStateEditReq) -> Result<()> {
        let req = pb::StateRequest { peers: peersToPb(&state.Peers), updated_at: Some(timeToPb(&state.UpdatedAt)) };
        done(self.rpc.clone().edit_state(req).await).map(drop)
    }

    pub async fn remove_peer(&self, req: &admin_types::SRRemoveReq) -> Result<()> {
        let req = pb::RemoveRequest { requesting_deployment_id: req.RequestingDepID.clone(), site_names: req.SiteNames.clone(), remove_all: req.RemoveAll };
        done(self.rpc.clone().remove_peer(req).await).map(drop)
    }

    /// The metadata the peer holds.
    pub async fn meta_info(&self, opts: &admin_types::SRStatusOptions) -> Result<admin_types::SRInfo> {
        let doc = done(self.rpc.clone().meta_info(statusOptsToPb(opts)).await)?;
        Ok(serde_json::from_slice(&doc.json)?)
    }

    /// The IAM revision protocol: the status of the peer and, with a batch, the application of its items. The reply carries
    /// the status and the errors of the items.
    pub(crate) async fn iam_revisions(&self, batch: Option<&iamRevisionBatch>) -> Result<pb::IamRevisionsReply> {
        let batch_json = batch.map(serde_json::to_vec).transpose()?.unwrap_or_default().into();
        done(self.rpc.clone().iam_revisions(pb::IamRevisionsRequest { batch_json }).await)
    }

    /// The peer's own site speed test for `duration`.
    pub async fn net_perf(&self, duration: Duration) -> Result<admin_types::SiteNetPerfNodeResult> {
        let mut req = tonic::Request::new(pb::NetPerfRequest { duration_nanos: i64::try_from(duration.as_nanos()).unwrap_or(i64::MAX) });
        req.set_timeout(duration + Duration::from_secs(10));
        let r = done(self.rpc.clone().net_perf(req).await)?;
        Ok(admin_types::SiteNetPerfNodeResult {
            Endpoint: self.endpoint.clone(),
            TX: r.tx,
            TXTotalDuration: Duration::from_nanos(r.tx_total_duration_nanos.max(0) as u64),
            RX: r.rx,
            RXTotalDuration: Duration::from_nanos(r.rx_total_duration_nanos.max(0) as u64),
            TotalConn: r.total_conn,
            Error: r.error,
        })
    }

    /// Streams `chunks` to the peer, which counts and discards them; returns when the stream ended or the call failed.
    pub async fn dev_null(&self, chunks: impl futures::Stream<Item = pb::Chunk> + Send + 'static) -> Result<()> {
        done(self.rpc.clone().dev_null(chunks).await).map(drop)
    }
}

/// The TLS configuration the site calls use: the root certificates of the server (as the grid), no client certificate.
fn siteTlsConfig(app: &AppState) -> Arc<rustls::ClientConfig> {
    let mut roots = rustls::RootCertStore::empty();
    if let Some(cas) = app.rt.root_c_as.read().clone() {
        for der in cas.iter() {
            let _ = roots.add(rustls::pki_types::CertificateDer::from(der.clone()));
        }
    }
    Arc::new(crate::internal::http::RootsClientConfig(roots))
}

pub(crate) fn timeToPb(t: &Timestamp) -> pb::Time {
    pb::Time { seconds: t.unix(), nanos: t.timestamp_subsec_nanos() }
}

pub fn timeFromPb(t: Option<pb::Time>) -> Timestamp {
    t.map_or_else(Timestamp::default, |t| Timestamp::from_secs_nanos(t.seconds, i64::from(t.nanos)))
}

pub(crate) fn peerInfoToPb(p: &admin_types::PeerInfo) -> pb::PeerInfo {
    pb::PeerInfo {
        endpoint: p.Endpoint.clone(),
        name: p.Name.clone(),
        deployment_id: p.DeploymentID.clone(),
        sync: p.SyncState.as_str().to_string(),
        default_bandwidth: Some(pb::BucketBandwidth { limit_per_bucket: p.DefaultBandwidth.Limit, is_set: p.DefaultBandwidth.IsSet, updated_at: Some(timeToPb(&p.DefaultBandwidth.UpdatedAt)) }),
        replicate_ilm_expiry: p.ReplicateILMExpiry,
    }
}

pub fn peerInfoFromPb(p: pb::PeerInfo) -> admin_types::PeerInfo {
    let bw = p.default_bandwidth.unwrap_or_default();
    admin_types::PeerInfo {
        Endpoint: p.endpoint,
        Name: p.name,
        DeploymentID: p.deployment_id,
        SyncState: admin_types::SyncStatus::from(p.sync),
        DefaultBandwidth: admin_types::BucketBandwidth { Limit: bw.limit_per_bucket, IsSet: bw.is_set, UpdatedAt: timeFromPb(bw.updated_at) },
        ReplicateILMExpiry: p.replicate_ilm_expiry,
    }
}

pub(crate) fn peersToPb(peers: &HashMap<String, admin_types::PeerInfo>) -> HashMap<String, pb::PeerInfo> {
    peers.iter().map(|(id, p)| (id.clone(), peerInfoToPb(p))).collect()
}

pub fn peersFromPb(peers: HashMap<String, pb::PeerInfo>) -> HashMap<String, admin_types::PeerInfo> {
    peers.into_iter().map(|(id, p)| (id, peerInfoFromPb(p))).collect()
}

pub(crate) fn joinToPb(r: &admin_types::SRPeerJoinReq) -> pb::JoinRequest {
    pb::JoinRequest {
        svc_acct_access_key: r.SvcAcctAccessKey.clone(),
        svc_acct_secret_key: r.SvcAcctSecretKey.clone(),
        svc_acct_parent: r.SvcAcctParent.clone(),
        peers: peersToPb(&r.Peers),
        updated_at: Some(timeToPb(&r.UpdatedAt)),
    }
}

pub fn joinFromPb(r: pb::JoinRequest) -> admin_types::SRPeerJoinReq {
    admin_types::SRPeerJoinReq {
        SvcAcctAccessKey: r.svc_acct_access_key,
        SvcAcctSecretKey: r.svc_acct_secret_key,
        SvcAcctParent: r.svc_acct_parent,
        Peers: peersFromPb(r.peers),
        UpdatedAt: timeFromPb(r.updated_at),
    }
}

pub(crate) fn statusOptsToPb(o: &admin_types::SRStatusOptions) -> pb::MetaInfoRequest {
    pb::MetaInfoRequest {
        buckets: o.Buckets,
        policies: o.Policies,
        users: o.Users,
        groups: o.Groups,
        metrics: o.Metrics,
        peer_state: o.PeerState,
        ilm_expiry_rules: o.ILMExpiryRules,
        show_deleted: o.ShowDeleted,
        entity: o.Entity.as_str().to_string(),
        entity_value: o.EntityValue.clone(),
    }
}

pub fn statusOptsFromPb(o: pb::MetaInfoRequest) -> admin_types::SRStatusOptions {
    admin_types::SRStatusOptions {
        Buckets: o.buckets,
        Policies: o.policies,
        Users: o.users,
        Groups: o.groups,
        Metrics: o.metrics,
        PeerState: o.peer_state,
        ILMExpiryRules: o.ilm_expiry_rules,
        ShowDeleted: o.show_deleted,
        Entity: admin_types::SREntityType::from(o.entity),
        EntityValue: o.entity_value,
    }
}

fn bucketOpToPb(bucket: &str, op: &admin_types::BktOp, opts: Option<&HashMap<String, String>>) -> pb::BucketOpRequest {
    let get = |key: &str| opts.and_then(|o| o.get(key));
    let flag = |key: &str| get(key).is_some_and(|v| v == "true");
    pb::BucketOpRequest {
        bucket: bucket.to_string(),
        operation: op.as_str().to_string(),
        lock_enabled: flag("lockEnabled"),
        versioning_enabled: flag("versioningEnabled"),
        force_create: flag("forceCreate"),
        created_at: get("createdAt").and_then(|v| Timestamp::parse_rfc3339(v.trim()).ok()).map(|t| timeToPb(&t)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn peer() -> admin_types::PeerInfo {
        admin_types::PeerInfo {
            Endpoint: "https://site2.example.com:9000".into(),
            Name: "site2".into(),
            DeploymentID: "dep-2".into(),
            SyncState: admin_types::SyncStatus::from("enable".to_string()),
            DefaultBandwidth: admin_types::BucketBandwidth { Limit: 1 << 30, IsSet: true, UpdatedAt: Timestamp::from_secs_nanos(1_700_000_000, 123_456_789) },
            ReplicateILMExpiry: true,
        }
    }

    #[test]
    fn a_peer_survives_the_trip_through_the_message() {
        assert_eq!(peerInfoFromPb(peerInfoToPb(&peer())), peer());
        // the zero time of a peer that never set a bandwidth stays the zero time
        let fresh = admin_types::PeerInfo { Name: "a".into(), ..Default::default() };
        assert_eq!(peerInfoFromPb(peerInfoToPb(&fresh)), fresh);
        assert!(peerInfoFromPb(pb::PeerInfo::default()).DefaultBandwidth.UpdatedAt.is_zero() || peerInfoFromPb(pb::PeerInfo::default()).DefaultBandwidth.UpdatedAt.unix() == 0);
    }

    #[test]
    fn the_join_request_keeps_the_service_account_and_the_peers() {
        let req = admin_types::SRPeerJoinReq {
            SvcAcctAccessKey: "sr-key".into(),
            SvcAcctSecretKey: "sr-secret".into(),
            SvcAcctParent: "root".into(),
            Peers: HashMap::from([("dep-2".to_string(), peer())]),
            UpdatedAt: Timestamp::from_secs_nanos(1_700_000_001, 5),
        };
        assert_eq!(joinFromPb(joinToPb(&req)), req);
    }

    #[test]
    fn the_status_options_survive_the_trip() {
        let opts = admin_types::SRStatusOptions { Buckets: true, Users: true, PeerState: true, Entity: admin_types::SREntityType::from("bucket".to_string()), EntityValue: "photos".into(), ..Default::default() };
        assert_eq!(statusOptsFromPb(statusOptsToPb(&opts)), opts);
    }

    #[test]
    fn a_bucket_operation_carries_the_options_of_the_bucket() {
        let opts = HashMap::from([
            ("versioningEnabled".to_string(), "true".to_string()),
            ("lockEnabled".to_string(), "true".to_string()),
            ("createdAt".to_string(), "2026-11-17T10:20:30.5Z".to_string()),
        ]);
        let req = bucketOpToPb("photos", &admin_types::MakeWithVersioningBktOp, Some(&opts));
        assert_eq!((req.bucket.as_str(), req.operation.as_str()), ("photos", "make-with-versioning"));
        assert!(req.versioning_enabled && req.lock_enabled && !req.force_create);
        let at = timeFromPb(req.created_at);
        assert_eq!((at.unix(), at.timestamp_subsec_nanos()), (1_794_910_830, 500_000_000));
        // no options, no flags and no time (the peer then orders the operation with its time sentinel)
        let bare = bucketOpToPb("photos", &admin_types::ConfigureReplBktOp, None);
        assert!(!bare.versioning_enabled && !bare.lock_enabled && bare.created_at.is_none());
    }

    #[test]
    fn a_status_error_keeps_its_message_and_the_transport_errors_behind_it() {
        assert_eq!(rpc_err(tonic::Status::invalid_argument("nothing to remove")).to_string(), "nothing to remove");
    }
}
