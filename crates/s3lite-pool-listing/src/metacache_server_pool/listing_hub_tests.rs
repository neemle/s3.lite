use crate::domain::policy;
use crate::internal::bucket::bandwidth;
use crate::internal::bucket::{cors, encryption, lifecycle, object::lock, replication, versioning};
use crate::internal::event;
use crate::s3_client::pkg::tags;
use crate::{
    BucketConfigChange, BucketConfigDocuments, BucketConfigRules, BucketConfigUpdates, BucketMetadata,
    BucketMetadataBroadcast, BucketMetadataRefresh, BucketMetadataRegistry, BucketMetadataStore, BucketMetadataUpdate,
    BucketReplicationSources, BucketStats, BucketStatsMap, ClusterDiagnostics, ClusterHardwareInfo,
    ClusterMetricStreams, ClusterStorageInfo, ClusterSystemInfo, ClusterUsageReports, CollectMetricsOpts,
    DailyAllTierStats, IamAccountPeerBroadcast, IamPeerBroadcast, MetricV2, NotificationPeerErr, PeerDirectory,
    PeerLocks, PeerRESTClient, PoolTopologyBroadcast, RealtimeMetrics, SRMetricsSummary, ServiceControlBroadcast,
    ServiceSignal, SpeedTestOpts, SpeedTestResult, StorageInfo, admin_types,
};
use anyhow::{Error, Result};
use futures::future::BoxFuture;
use s3lite_ctx::Ctx;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_time::Timestamp;
use s3lite_types::reloc::iam::IAMUserType;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;

macro_rules! unexpected_calls {
    ($(fn $method:ident<$($borrow:lifetime),*>($receiver:ty $(, $arg:ident: $kind:ty)*) -> $out:ty;)*) => {
        $(
            fn $method<$($borrow,)* 'future>(self: $receiver, $($arg: $kind),*) -> BoxFuture<'future, $out>
            where
                $($borrow: 'future,)*
                Self: 'future,
            {
                panic!("unexpected listing hub call: {}", stringify!($method));
            }
        )*
    };
}

pub(super) struct BucketMetadataLookup;

s3lite_service_core::impl_hub_any!(BucketMetadataLookup);

impl BucketConfigDocuments for BucketMetadataLookup {
    unexpected_calls! {
        fn get_bucket_policy<'s, 'b>(&'s Self, _bucket: &'b str) -> Result<(Arc<policy::BucketPolicy>, Timestamp)>;
        fn get_tagging_config<'s, 'b>(&'s Self, _bucket: &'b str) -> Result<(Arc<tags::Tags>, Timestamp)>;
        fn get_sse_config<'s, 'b>(&'s Self, _bucket: &'b str) -> Result<(Arc<encryption::BucketSSEConfig>, Timestamp)>;
        fn get_cors_config_xml<'s, 'b>(&'s Self, _bucket: &'b str) -> Result<(Vec<u8>, Timestamp)>;
    }

    fn get_resident_cors_config(&self, _: &str) -> Result<(Arc<cors::Config>, Timestamp)> {
        panic!("bucket existence does not read CORS");
    }
}

impl BucketConfigRules for BucketMetadataLookup {
    unexpected_calls! {
        fn get_lifecycle_config<'s, 'b>(&'s Self, _bucket: &'b str) -> Result<(Arc<lifecycle::Lifecycle>, Timestamp)>;
        fn get_notification_config<'s, 'b>(&'s Self, _bucket: &'b str) -> Result<Option<Arc<event::Config>>>;
        fn get_object_lock_config<'s, 'b>(&'s Self, _bucket: &'b str) -> Result<(Arc<lock::Config>, Timestamp)>;
        fn get_versioning_config<'s, 'b>(&'s Self, _bucket: &'b str) -> Result<(Option<Arc<versioning::Versioning>>, Timestamp)>;
        fn get_quota_config<'s, 'c, 'b>(&'s Self, _ctx: &'c Ctx, _bucket: &'b str) -> Result<(Option<Arc<admin_types::BucketQuota>>, Timestamp)>;
    }
}

impl BucketReplicationSources for BucketMetadataLookup {
    unexpected_calls! {
        fn get_replication_config<'s, 'c, 'b>(&'s Self, _ctx: &'c Ctx, _bucket: &'b str) -> Result<(Arc<replication::Config>, Timestamp)>;
        fn get_bucket_targets_config<'s, 'b>(&'s Self, _bucket: &'b str) -> Result<Arc<admin_types::BucketTargets>>;
        fn get_config_from_disk<'s, 'c, 'b>(&'s Self, _ctx: &'c Ctx, _bucket: &'b str) -> Result<BucketMetadata>;
        fn created_at<'s, 'b>(&'s Self, _bucket: &'b str) -> Result<Timestamp>;
    }
}

impl BucketConfigUpdates for BucketMetadataLookup {
    unexpected_calls! {
        fn update<'s, 'c, 'b, 'f>(
            &'s Self, _ctx: &'c Ctx, _bucket: &'b str, _file: &'f str, _data: Vec<u8>
        ) -> Result<Timestamp>;
        fn delete<'s, 'c, 'b, 'f>(&'s Self, _ctx: &'c Ctx, _bucket: &'b str, _file: &'f str) -> Result<Timestamp>;
        fn update_and_parse_metadata<'s, 'c, 'a>(
            &'s Self, _ctx: &'c Ctx, _change: BucketConfigChange<'a>
        ) -> (BucketMetadataUpdate, Option<Error>);
        fn update_expiry_lc_config<'s, 'c, 'b, 'e>(
            &'s Self, _ctx: &'c Ctx, _bucket: &'b str, _expiry: Option<&'e str>, _changed: Timestamp
        ) -> Result<()>;
    }
}

impl BucketMetadataStore for BucketMetadataLookup {
    unexpected_calls! {
        fn save_metadata<'s, 'c, 'o, 'm>(
            &'s Self, _ctx: &'c Ctx, _object_api: &'o Arc<dyn ObjectLayer>, _metadata: &'m mut BucketMetadata
        ) -> Result<()>;
    }

    fn set(&self, _: &str, _: BucketMetadata) {
        panic!("bucket existence does not write metadata");
    }

    fn get_value(&self, bucket: &str) -> (BucketMetadata, Result<()>) {
        (
            BucketMetadata {
                name: bucket.into(),
                ..Default::default()
            },
            Ok(()),
        )
    }
}

impl BucketMetadataRegistry for BucketMetadataLookup {
    unexpected_calls! {
        fn initialize<'c>(
            Arc<Self>, _ctx: &'c Ctx, _buckets: Vec<String>, _object_api: Option<Arc<dyn ObjectLayer>>
        ) -> Result<()>;
    }

    fn initialized(&self) -> bool {
        true
    }

    fn remove_entries(&self, _: &[String]) {
        panic!("bucket existence does not remove metadata");
    }

    fn count(&self) -> usize {
        panic!("bucket existence does not count buckets");
    }
}

impl BucketMetadataRefresh for BucketMetadataLookup {
    fn reset(&self) {
        panic!("bucket existence does not clear metadata");
    }
}

pub(super) struct ListingPeer(pub(super) Arc<PeerRESTClient>);

s3lite_service_core::impl_hub_any!(ListingPeer);

impl PeerDirectory for ListingPeer {
    fn peer_clients(&self) -> &[Arc<PeerRESTClient>] {
        std::slice::from_ref(&self.0)
    }

    fn rest_client_from_hash(&self, path: &str) -> Option<Arc<PeerRESTClient>> {
        assert_eq!(path, "photos");
        Some(self.0.clone())
    }

    fn get_peer_online_count(&self) -> (i32, i32) {
        (0, 1)
    }
}

impl IamPeerBroadcast for ListingPeer {
    unexpected_calls! {
        fn delete_policy<'s, 'c, 'p>(&'s Self, _ctx: &'c Ctx, _name: &'p str) -> Vec<NotificationPeerErr>;
        fn load_policy<'s, 'c, 'p>(&'s Self, _ctx: &'c Ctx, _name: &'p str) -> Vec<NotificationPeerErr>;
        fn load_policy_mapping<'s, 'c, 'u>(&'s Self, _ctx: &'c Ctx, _user: &'u str, _user_type: IAMUserType, _is_group: bool) -> Vec<NotificationPeerErr>;
        fn delete_user<'s, 'c, 'a>(&'s Self, _ctx: &'c Ctx, _access_key: &'a str) -> Vec<NotificationPeerErr>;
        fn load_user_by_access_key<'s, 'c, 'a>(&'s Self, _ctx: &'c Ctx, _access_key: &'a str, _temp: bool) -> Vec<NotificationPeerErr>;
    }
}

impl IamAccountPeerBroadcast for ListingPeer {
    unexpected_calls! {
        fn load_group<'s, 'c, 'g>(&'s Self, _ctx: &'c Ctx, _group: &'g str) -> Vec<NotificationPeerErr>;
        fn delete_service_account<'s, 'c, 'a>(&'s Self, _ctx: &'c Ctx, _access_key: &'a str) -> Vec<NotificationPeerErr>;
        fn load_service_account<'s, 'c, 'a>(&'s Self, _ctx: &'c Ctx, _access_key: &'a str) -> Vec<NotificationPeerErr>;
    }
}

impl BucketMetadataBroadcast for ListingPeer {
    unexpected_calls! {
        fn load_bucket_metadata<'s, 'c, 'b>(&'s Self, _ctx: &'c Ctx, _bucket: &'b str) -> ();
        fn delete_bucket_metadata<'s, 'c, 'b>(&'s Self, _ctx: &'c Ctx, _bucket: &'b str) -> ();
        fn load_transition_tier_config<'s, 'c>(&'s Self, _ctx: &'c Ctx) -> ();
        fn delete_upload_id<'s, 'c, 'u>(&'s Self, _ctx: &'c Ctx, _upload_id: &'u str) -> ();
    }
}

impl PoolTopologyBroadcast for ListingPeer {
    unexpected_calls! {
        fn reload_pool_meta<'s, 'c>(&'s Self, _ctx: &'c Ctx) -> ();
        fn stop_rebalance<'s, 'c>(&'s Self, _ctx: &'c Ctx) -> ();
        fn load_rebalance_meta<'s, 'c>(&'s Self, _ctx: &'c Ctx, _start: bool) -> ();
    }
}

impl ServiceControlBroadcast for ListingPeer {
    unexpected_calls! {
        fn signal_config_reload<'s, 'u>(&'s Self, _subsystem: &'u str) -> Vec<NotificationPeerErr>;
        fn signal_service_v2<'s>(&'s Self, _signal: ServiceSignal, _dry_run: bool, _execute_at: Option<Timestamp>) -> Vec<NotificationPeerErr>;
        fn service_freeze<'s, 'c>(&'s Self, _ctx: &'c Ctx, _freeze: bool) -> Vec<NotificationPeerErr>;
        fn reload_site_replication_config<'s, 'c>(&'s Self, _ctx: &'c Ctx) -> Vec<Option<Error>>;
    }
}

impl ClusterUsageReports for ListingPeer {
    unexpected_calls! {
        fn get_cluster_all_bucket_stats<'s, 'c>(&'s Self, _ctx: &'c Ctx) -> Vec<BucketStatsMap>;
        fn get_cluster_bucket_stats<'s, 'c, 'b>(&'s Self, _ctx: &'c Ctx, _bucket: &'b str) -> Vec<BucketStats>;
        fn get_cluster_site_metrics<'s, 'c>(&'s Self, _ctx: &'c Ctx) -> Vec<SRMetricsSummary>;
        fn get_last_day_tier_stats<'s, 'c>(&'s Self, _ctx: &'c Ctx) -> DailyAllTierStats;
        fn get_bandwidth_reports<'s, 'c, 'b>(&'s Self, _ctx: &'c Ctx, _buckets: &'b [String]) -> bandwidth::BucketBandwidthReport;
    }
}

impl ClusterMetricStreams for ListingPeer {
    unexpected_calls! {
        fn get_metrics<'s, 'c>(&'s Self, _ctx: &'c Ctx, _kind: admin_types::MetricType, _options: CollectMetricsOpts) -> Vec<RealtimeMetrics>;
        fn get_resource_metrics<'s, 'c>(&'s Self, _ctx: &'c Ctx) -> Option<mpsc::Receiver<MetricV2>>;
        fn get_bucket_metrics<'s, 'c>(&'s Self, _ctx: &'c Ctx) -> Option<mpsc::Receiver<MetricV2>>;
        fn get_cluster_metrics<'s, 'c>(&'s Self, _ctx: &'c Ctx) -> Option<mpsc::Receiver<MetricV2>>;
        fn get_replication_mrf<'s, 'c, 'b, 'n>(&'s Self, _ctx: &'c Ctx, _bucket: &'b str, _node: &'n str) -> mpsc::Receiver<admin_types::ReplicationMRF>;
    }
}

impl ClusterHardwareInfo for ListingPeer {
    unexpected_calls! {
        fn get_cp_us<'s, 'c>(&'s Self, _ctx: &'c Ctx) -> Vec<admin_types::CPUs>;
        fn get_net_info<'s, 'c>(&'s Self, _ctx: &'c Ctx) -> Vec<admin_types::NetInfo>;
        fn get_partitions<'s, 'c>(&'s Self, _ctx: &'c Ctx) -> Vec<admin_types::Partitions>;
        fn get_os_info<'s, 'c>(&'s Self, _ctx: &'c Ctx) -> Vec<admin_types::OSInfo>;
        fn get_mem_info<'s, 'c>(&'s Self, _ctx: &'c Ctx) -> Vec<admin_types::MemInfo>;
    }
}

impl ClusterSystemInfo for ListingPeer {
    unexpected_calls! {
        fn get_proc_info<'s, 'c>(&'s Self, _ctx: &'c Ctx) -> Vec<admin_types::ProcInfo>;
        fn get_sys_config<'s, 'c>(&'s Self, _ctx: &'c Ctx) -> Vec<admin_types::SysConfig>;
        fn get_sys_services<'s, 'c>(&'s Self, _ctx: &'c Ctx) -> Vec<admin_types::SysServices>;
        fn get_sys_errors<'s, 'c>(&'s Self, _ctx: &'c Ctx) -> Vec<admin_types::SysErrors>;
        fn server_info<'s, 'c>(&'s Self, _ctx: &'c Ctx, _metrics: bool) -> Vec<admin_types::ServerProperties>;
    }
}

impl ClusterStorageInfo for ListingPeer {
    unexpected_calls! {
        fn storage_info<'s, 'c, 'o>(&'s Self, _ctx: &'c Ctx, _objects: &'o dyn ObjectLayer, _metrics: bool) -> StorageInfo;
        fn background_heal_status<'s, 'c>(&'s Self, _ctx: &'c Ctx) -> (Vec<admin_types::BgHealState>, Vec<NotificationPeerErr>);
        fn get_locks<'s, 'c, 'h>(&'s Self, _ctx: &'c Ctx, _host: &'h str) -> Vec<Option<PeerLocks>>;
    }
}

impl ClusterDiagnostics for ListingPeer {
    unexpected_calls! {
        fn netperf<'s, 'c>(&'s Self, _ctx: &'c Ctx, _duration: Duration) -> Vec<admin_types::NetperfNodeResult>;
        fn speed_test<'s, 'c>(&'s Self, _ctx: &'c Ctx, _options: SpeedTestOpts) -> Vec<SpeedTestResult>;
        fn drive_speed_test<'s, 'c>(&'s Self, _ctx: &'c Ctx, _options: admin_types::DriveSpeedTestOpts) -> mpsc::Receiver<admin_types::DriveSpeedTestResult>;
    }
}
