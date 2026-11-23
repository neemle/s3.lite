//! The statistics of the replication of a bucket, the counters of the proxied reads, and the tier statistics of the usage.
use s3lite_bucket_rules::domain::bucket_rules::replication;
use s3lite_metrics::metrics;
use s3lite_metrics::lowered_metrics::DataUsageInfoTiers;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_replication::{GET_OBJECT_API, HEAD_OBJECT_API};
use s3lite_service_core::cmd::tiers;
use s3lite_service_core::cmd::hub_ports::{ReplicationNodeQueueStats, ReplicationStatsReports};
use s3lite_types::cmd::data_usage_utils::DataUsageInfo;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use crate::replication::{Replication, SOURCE};
use crate::support::TestServer;
use s3lite_types::reloc::usage_cache::{AllTierStats, TierStats};

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_node_reports_the_queue_the_transfers_and_the_proxied_calls_of_a_bucket() {
    let replication = Replication::start("repl-stats").await;
    replication.put("object", &[1u8; 3000]).await;
    replication.wait_for_status("object", "COMPLETED").await;
    let stats = replication.server.app.repl.replication_stats.clone().expect("the replication statistics");

    let node = stats.get_node_queue_stats(SOURCE);
    assert!(!node.node_name.is_empty() || node.uptime >= 0);
    assert!(node.tgt_xfer_stats.contains_key(&replication.arn), "the target has transfers: {:?}", node.tgt_xfer_stats.keys().collect::<Vec<_>>());
    assert!(stats.get_node_queue_stats("no-such-bucket").tgt_xfer_stats.is_empty());

    stats.inc_proxy(SOURCE, GET_OBJECT_API, false);
    stats.inc_proxy(SOURCE, GET_OBJECT_API, true);
    stats.inc_proxy(SOURCE, HEAD_OBJECT_API, false);
    let proxied = stats.get_proxy_stats(SOURCE);
    // a failed call is counted as failed, not as a total
    assert_eq!((proxied.get_total, proxied.get_failed_total, proxied.head_total), (1, 1, 1));
    assert_eq!(stats.get_proxy_stats("no-such-bucket").get_total, 0);

    let latest = stats.get_latest_replication_stats(SOURCE).await;
    assert!(latest.proxy_stats.get_total <= 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_usage_reports_the_tiers_the_objects_were_moved_to() {
    let server = TestServer::start("usage-tiers").await;
    let tiers = &server.app.tiers;
    let mut usage = DataUsageInfo::default();
    assert!(usage.tier_stats(tiers).is_empty() && usage.tier_metrics().is_empty(), "no tier statistics");

    let mut all = AllTierStats::default();
    all.tiers.insert("COLD".to_string(), TierStats { total_size: 4096, num_versions: 3, num_objects: 2 });
    usage.tier_stats = Some(Box::new(all));
    assert!(usage.tier_stats(tiers).is_empty(), "no tier is configured on this server");
    let metrics = usage.tier_metrics();
    assert_eq!(metrics.len(), 3, "bytes, objects and versions of the tier");
    assert!(metrics.iter().any(|metric| metric.value == 4096.0 && metric.variable_labels.get("tier").map(String::as_str) == Some("COLD")));
}
