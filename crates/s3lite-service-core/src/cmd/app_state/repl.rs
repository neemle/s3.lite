//! Process-state context `repl`: Bucket and site replication, bucket targets, bandwidth monitor, transports.
#![warn(unused_must_use)]
use crate::cmd::hub_ports::{
    BucketTargetsHandle, DisabledSiteReplication, ReplicationPoolHandle, ReplicationScheduling,
    ReplicationStatsHandle, SiteReplicationHandle,
};
use crate::cmd::site_replication_types::{SiteReplicatorCred, SiteResyncMetrics};
use s3lite_state::Svc;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use std::sync::LazyLock;
use std::sync::atomic::AtomicBool;
use crate::internal::bucket::bandwidth;
use crate::internal::http::RoundTripper;
use crate::internal::once;
use std::sync::Arc;

/// The roundtripper for external (not peer) servers: set by the API config reload, read by the batch jobs and federation.
impl ReplState {
    pub fn instance_transport(&self) -> Option<Arc<dyn RoundTripper>> {
        self.remote_instance_transport.read().unwrap().clone()
    }

    pub fn set_instance_transport(&self, tr: Arc<dyn RoundTripper>) {
        *self.remote_instance_transport.write().unwrap() = Some(tr);
    }
}

s3lite_state::state_struct! {
    /// Bucket and site replication, bucket targets, bandwidth monitor, transports.
    pub struct ReplState {
        /// Was `static globalReplicationPool`.
        pub replication_pool: LazyLock<once::Singleton<dyn ReplicationPoolHandle>> = LazyLock::new(once::new_singleton::<dyn ReplicationPoolHandle>);
        /// Was `static globalReplicationStats`.
        pub replication_stats: Svc<dyn ReplicationStatsHandle> = Svc::new();
        /// Was `static globalBucketMonitor`.
        /// The decisions of the ILM expiry paths and the queueing of the heal: installed with the replication background.
        pub scheduling: Svc<dyn ReplicationScheduling> = Svc::new();
        pub bucket_monitor: Svc<bandwidth::Monitor> = Svc::new();
        /// Was `static globalBucketTargetSys`.
        pub bucket_target_sys: Svc<dyn BucketTargetsHandle> = Svc::new();
        /// Cluster replication manager.
        /// Was `static globalSiteReplicationSys`.
        pub site_replication_sys: LazyLock<Svc<dyn SiteReplicationHandle>> = LazyLock::new(|| Svc::with(Arc::new(DisabledSiteReplication)));
        /// Was `static globalSiteReplicatorCred`.
        pub site_replicator_cred: LazyLock<SiteReplicatorCred> = LazyLock::new(Default::default);
        /// Cluster replication resync metrics
        /// Was `static globalSiteResyncMetrics`.
        pub site_resync_metrics: Svc<SiteResyncMetrics> = Svc::new();
        /// Was `static globalRemoteTargetTransport`.
        pub remote_target_transport: Svc<dyn RoundTripper> = Svc::new();
        /// getRemoteInstanceTransport contains a roundtripper for external (not peers) servers
        /// Was `static remoteInstanceTransport`.
        pub remote_instance_transport: std::sync::LazyLock<std::sync::RwLock<Option<Arc<dyn RoundTripper>>>> = std::sync::LazyLock::new(|| std::sync::RwLock::new(None));
        /// Read once at startup. Enable only after every participating node is fixed.
        /// Was `static globalSiteReplicationMetadataTombstones`.
        pub site_replication_metadata_tombstones: AtomicBool = AtomicBool::new(false);
    }
}
