//! AppState context `repl`: Bucket and site replication, bucket targets, bandwidth monitor, transports.
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use super::super::*;
use crate::prelude::*;
use std::sync::LazyLock;
use std::sync::atomic::AtomicBool;
use crate::internal::bucket::bandwidth;
use crate::vendor::net_http as http;
use crate::internal::bucket::replication;
use crate::internal::once;
use crate::vendor::net_http;
use parking_lot::RwLock;
use s3lite_rpc_proto::cmd::peer_s3_common::*;
use std::io::Read;
use std::sync::Arc;

/// The roundtripper for external (not peer) servers: set by the API config reload, read by the batch jobs and federation.
impl ReplState {
    pub fn instance_transport(&self) -> Option<Arc<dyn http::RoundTripper>> {
        self.remote_instance_transport.read().unwrap().clone()
    }

    pub fn set_instance_transport(&self, tr: Arc<dyn http::RoundTripper>) {
        *self.remote_instance_transport.write().unwrap() = Some(tr);
    }
}

s3lite_state::state_struct! {
    /// Bucket and site replication, bucket targets, bandwidth monitor, transports.
    pub struct ReplState {
        /// Was `static globalReplicationPool`.
        pub replication_pool: LazyLock<once::Singleton<ReplicationPool>> = LazyLock::new(once::NewSingleton::<ReplicationPool>);
        /// Was `static globalReplicationStats`.
        pub replication_stats: arc_swap::ArcSwapOption<ReplicationStats> = arc_swap::ArcSwapOption::const_empty();
        /// Was `static globalBucketMonitor`.
        pub bucket_monitor: Svc<bandwidth::Monitor> = Svc::new();
        /// Was `static globalBucketTargetSys`.
        pub bucket_target_sys: Svc<BucketTargetSys> = Svc::new();
        /// Cluster replication manager.
        /// Was `static globalSiteReplicationSys`.
        pub site_replication_sys: LazyLock<Arc<SiteReplicationSys>> = LazyLock::new(|| Arc::new(Default::default()));
        /// Was `static globalSiteReplicatorCred`.
        pub site_replicator_cred: LazyLock<siteReplicatorCred> = LazyLock::new(Default::default);
        /// Cluster replication resync metrics
        /// Was `static globalSiteResyncMetrics`.
        pub site_resync_metrics: Svc<siteResyncMetrics> = Svc::new();
        /// Was `static globalRemoteTargetTransport`.
        pub remote_target_transport: Svc<dyn crate::vendor::net_http::RoundTripper> = Svc::new();
        /// getRemoteInstanceTransport contains a roundtripper for external (not peers) servers
        /// Was `static remoteInstanceTransport`.
        pub remote_instance_transport: std::sync::LazyLock<std::sync::RwLock<Option<Arc<dyn http::RoundTripper>>>> = std::sync::LazyLock::new(|| std::sync::RwLock::new(None));
        /// Read once at startup. Enable only after every participating node is fixed.
        /// Was `static globalSiteReplicationMetadataTombstones`.
        pub site_replication_metadata_tombstones: AtomicBool = AtomicBool::new(false);
    }
}
