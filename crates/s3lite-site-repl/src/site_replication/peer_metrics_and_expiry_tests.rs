//! The helpers of the site replication system: how the metrics of the peers are added up, how the expiry rules
//! of the sites are merged into the lifecycle of a bucket, and the credential of the site replicator.

use base64::Engine;
use crate::{
    BucketMetadata, ERR_SR_NOT_ENABLED, SRMetric, SRMetricsSummary, admin_types,
    merge_expiry_with_lc_config, rules_by_id,
};
use std::collections::HashMap;
use s3lite_time::Timestamp;
use crate::internal::bucket::lifecycle;
use crate::site_replication::equal_site::merge_target_metric;
use crate::s3_client::pkg::replication;
use super::*;
use crate::admin_types::ProxyMetric;
use s3lite_types::reloc::replication::{ActiveWorkerStat, InQueueMetric, QStat, XferStats};

fn at(secs: i64) -> Timestamp {
    Timestamp::from_secs_nanos(secs, 0)
}

fn transfer(curr: f64, avg: f64, peak: f64) -> XferStats {
    XferStats { curr, avg, peak, ..Default::default() }
}

fn reported(endpoint: &str, last_online: i64, count: i64) -> SRMetric {
    let mut metric = SRMetric {
        deployment_id: format!("dep-{endpoint}"),
        endpoint: endpoint.to_string(),
        last_online: at(last_online),
        online: true,
        replicated_count: count,
        replicated_size: count * 10,
        ..Default::default()
    };
    metric.failed.totals.count = 1.0;
    metric.failed.err_counts.insert("AccessDenied".to_string(), 2);
    metric.xfer_stats.insert("Large".to_string(), transfer(1.0, 2.0, 5.0));
    metric
}

fn peer(workers_max: i32, queue_count: f64, metrics: Vec<(&str, SRMetric)>) -> SRMetricsSummary {
    let mut summary = SRMetricsSummary {
        active_workers: ActiveWorkerStat { curr: 1, avg: 1.5, max: workers_max, ..Default::default() },
        replica_size: 100,
        replica_count: 3,
        queued: InQueueMetric { max: QStat { count: queue_count, bytes: queue_count * 2.0 }, ..Default::default() },
        proxied: ProxyMetric { get_total: 4, ..Default::default() },
        ..Default::default()
    };
    summary.metrics.extend(metrics.into_iter().map(|(id, metric)| (id.to_string(), metric)));
    summary
}

#[test]
fn the_metrics_of_the_peers_are_added_up_and_the_longest_online_endpoint_wins() {
    let mut summary = admin_types::SRMetricsSummary::default();
    add_peer_metrics(&mut summary, &peer(3, 5.0, vec![("dep-b", reported("https://b", 200, 2))]));
    add_peer_metrics(&mut summary, &peer(9, 4.0, vec![("dep-b", reported("https://b-other", 100, 3)), ("dep-c", reported("https://c", 50, 1))]));

    assert_eq!(summary.active_workers.curr, 2);
    assert_eq!(summary.replica_size, 200);
    assert_eq!(summary.replica_count, 6);
    assert_eq!(summary.proxied.get_total, 8);
    assert_eq!(summary.active_workers.max, 12, "a larger maximum is added, as the original does");
    assert_eq!(summary.queued.max.count, 5.0, "the larger queue is the one that is kept");
}

#[test]
fn the_target_reported_by_both_peers_is_merged_and_the_longest_online_endpoint_wins() {
    let mut summary = admin_types::SRMetricsSummary::default();
    add_peer_metrics(&mut summary, &peer(3, 5.0, vec![("dep-b", reported("https://b", 200, 2))]));
    add_peer_metrics(&mut summary, &peer(9, 4.0, vec![("dep-b", reported("https://b-other", 100, 3)), ("dep-c", reported("https://c", 50, 1))]));

    let merged = summary.metrics.get(&"dep-b".to_string()).expect("the target reported by both peers");
    assert_eq!(merged.replicated_count, 5);
    assert_eq!(merged.replicated_size, 50);
    assert_eq!(merged.endpoint, "https://b-other", "the report of the node that was online the longest");
    assert!(merged.failed.err_counts.contains_key("AccessDenied"));
    assert_eq!(merged.failed.totals.count, 2.0);
    assert!(summary.metrics.get(&"dep-c".to_string()).is_some());
}

#[test]
fn a_queue_that_is_smaller_than_the_known_one_does_not_replace_it() {
    let mut summary = admin_types::SRMetricsSummary::default();
    add_peer_metrics(&mut summary, &peer(3, 5.0, Vec::new()));
    add_peer_metrics(&mut summary, &peer(1, 2.0, Vec::new()));
    assert_eq!(summary.queued.max.count, 5.0);
    assert_eq!(summary.queued.max.bytes, 10.0);
    assert_eq!(summary.active_workers.max, 3);
}

#[test]
fn the_transfer_rates_of_a_target_are_summed_and_the_peak_is_the_highest() {
    let mut first = reported("https://b", 100, 1);
    first.xfer_stats.insert("Small".to_string(), transfer(0.5, 0.5, 1.0));
    let known = merge_target_metric(None, &first);
    assert_eq!(known.xfer_stats.get(&replication::MetricName::from("Large".to_string())).map(|stats| stats.peak_rate), Some(5.0));

    let mut second = reported("https://b", 100, 1);
    second.xfer_stats.clear();
    second.xfer_stats.insert("Large".to_string(), transfer(3.0, 4.0, 2.0));
    let merged = merge_target_metric(Some(known), &second);
    let large = merged.xfer_stats.get(&replication::MetricName::from("Large".to_string())).expect("large uploads");
    assert_eq!((large.curr_rate, large.avg_rate, large.peak_rate), (4.0, 6.0, 5.0), "rates are added, the higher peak stays");
    assert!(merged.xfer_stats.get(&replication::MetricName::from("Small".to_string())).is_some(), "what only one report has is kept");
}

#[test]
fn the_endpoint_of_a_site_is_found_by_its_address() {
    let site = SiteReplicationSys::default();
    assert!(site.get_depl_id_for_endpoint("").unwrap_err().to_string().contains("no deployment id found"));
    assert_eq!(site.get_depl_id_for_endpoint("http://a").unwrap_err().to_string(), ERR_SR_NOT_ENABLED.to_string(), "no setup");

    *site.enabled.write() = true;
    site.state.write().peers.insert("dep-a".to_string(), admin_types::PeerInfo { endpoint: "http://a".to_string(), deployment_id: "dep-a".to_string(), ..Default::default() });
    assert_eq!(site.get_depl_id_for_endpoint("http://a").unwrap(), "dep-a");
    assert!(site.get_depl_id_for_endpoint("http://unknown").unwrap_err().to_string().contains("http://unknown"));
}

fn expiry(id: &str, days: u32) -> String {
    format!("<Rule><ID>{id}</ID><Status>Enabled</Status><Filter><Prefix>{id}/</Prefix></Filter><Expiration><Days>{days}</Days></Expiration></Rule>")
}

fn expiry_and_transition(id: &str) -> String {
    format!("<Rule><ID>{id}</ID><Status>Enabled</Status><Filter><Prefix>{id}/</Prefix></Filter><Expiration><Days>90</Days></Expiration><Transition><Days>30</Days><StorageClass>COLD</StorageClass></Transition></Rule>")
}

fn transition_only(id: &str) -> String {
    format!("<Rule><ID>{id}</ID><Status>Enabled</Status><Filter><Prefix>{id}/</Prefix></Filter><Transition><Days>30</Days><StorageClass>COLD</StorageClass></Transition></Rule>")
}

fn document(rules: &[String]) -> String {
    format!("<LifecycleConfiguration>{}</LifecycleConfiguration>", rules.concat())
}

fn metadata_with(rules: &[String]) -> BucketMetadata {
    BucketMetadata { lifecycle_config_xml: document(rules).into_bytes(), ..Default::default() }
}

fn encoded(rules: &[String]) -> String {
    base64::engine::general_purpose::STANDARD.encode(document(rules))
}

fn merged_rules(metadata: &BucketMetadata, latest: Option<&str>) -> HashMap<String, lifecycle::Rule> {
    let xml = merge_expiry_with_lc_config("photos", metadata, latest, at(1_700_000_000)).expect("merged");
    rules_by_id(&lifecycle::Lifecycle::unmarshal_xml_bytes(&xml).expect("a lifecycle document"))
}

#[test]
fn a_pure_expiry_rule_the_latest_configuration_dropped_is_removed() {
    let metadata = metadata_with(&[expiry("old", 10), expiry("kept", 20)]);
    let rules = merged_rules(&metadata, Some(&encoded(&[expiry("kept", 20)])));
    assert!(!rules.contains_key("old"));
    assert!(rules.contains_key("kept"));
}

#[test]
fn only_the_expiry_of_a_rule_with_a_transition_is_dropped() {
    let metadata = metadata_with(&[expiry_and_transition("tiered"), transition_only("moved")]);
    let rules = merged_rules(&metadata, Some(&encoded(&[expiry("fresh", 5)])));
    let tiered = rules.get("tiered").expect("the rule keeps its transition");
    assert!(tiered.expiration.is_null() && !tiered.transition.is_null());
    assert!(rules.get("moved").is_some_and(|rule| !rule.transition.is_null()), "a rule without expiry is not touched");
    assert!(rules.contains_key("fresh"));
}

#[test]
fn a_rule_that_is_in_both_takes_the_latest_expiry_and_keeps_its_transition() {
    let metadata = metadata_with(&[expiry_and_transition("shared")]);
    let rules = merged_rules(&metadata, Some(&encoded(&[expiry("shared", 7)])));
    let shared = rules.get("shared").expect("the merged rule");
    assert!(!shared.transition.is_null(), "the transition of this site stays");
    assert!(!shared.expiration.is_null());
}

#[test]
fn nothing_is_written_when_no_rule_is_left() {
    let metadata = metadata_with(&[expiry("only", 10)]);
    let xml = merge_expiry_with_lc_config("photos", &metadata, Some(&encoded(&[])), at(1)).expect("merged");
    assert!(xml.is_empty());
    assert!(merge_expiry_with_lc_config("photos", &BucketMetadata::default(), None, at(1)).expect("merged").is_empty());
}

#[test]
fn a_document_that_does_not_parse_is_refused() {
    let broken = BucketMetadata { lifecycle_config_xml: b"<nope".to_vec(), ..Default::default() };
    assert!(merge_expiry_with_lc_config("photos", &broken, None, at(1)).is_err());
    assert!(merge_expiry_with_lc_config("photos", &BucketMetadata::default(), Some("not base64!"), at(1)).is_err());
}

#[test]
fn the_expiry_replication_is_on_when_every_site_has_it() {
    let site = |on: bool| admin_types::PeerInfo { replicate_ilm_expiry: on, ..Default::default() };
    let mut sites = HashMap::from([("a".to_string(), site(true)), ("b".to_string(), site(true))]);
    assert!(ilm_expiry_replication_enabled(&sites));
    sites.insert("c".to_string(), site(false));
    assert!(!ilm_expiry_replication_enabled(&sites));
}

#[test]
fn merged_target_metrics_keep_the_longest_online_endpoint_and_sum_each_failure_window() {
    use std::time::Duration;

    let mut established = reported("https://north.test", 100, 7);
    established.deployment_id = "north".into();
    established.total_downtime = Duration::from_secs(12);
    established.latency = admin_types::LatencyStat {
        curr: Duration::from_millis(3),
        avg: Duration::from_millis(5),
        max: Duration::from_millis(9),
    };
    established.failed.last_minute = admin_types::RStat { count: 2.0, bytes: 17 };
    established.failed.last_hour = admin_types::RStat { count: 5.0, bytes: 50 };
    established.failed.totals = admin_types::RStat { count: 8.0, bytes: 99 };
    let mut restarted = reported("https://alternate.test", 170, 4);
    restarted.online = false;
    restarted.total_downtime = Duration::from_secs(1);
    restarted.latency.curr = Duration::from_millis(30);
    restarted.failed.last_minute = admin_types::RStat { count: 1.0, bytes: 8 };
    restarted.failed.last_hour = admin_types::RStat { count: 3.0, bytes: 41 };
    restarted.failed.totals = admin_types::RStat { count: 4.0, bytes: 48 };
    restarted.failed.err_counts.clear();

    let initial = merge_target_metric(None, &established);
    let prior_errors = initial.failed.err_counts.clone();
    let merged = merge_target_metric(Some(initial), &restarted);
    assert_eq!((merged.deployment_id.as_str(), merged.endpoint.as_str()), ("north", "https://north.test"));
    assert_eq!(merged.last_online, at(100));
    assert!(merged.online);
    assert_eq!(merged.total_downtime, Duration::from_secs(12));
    assert_eq!(merged.latency, established.latency);
    assert_eq!((merged.replicated_count, merged.replicated_size), (11, 110));
    assert_eq!(merged.failed.last_minute, admin_types::RStat { count: 3.0, bytes: 25 });
    assert_eq!(merged.failed.last_hour, admin_types::RStat { count: 8.0, bytes: 91 });
    assert_eq!(merged.failed.totals, admin_types::RStat { count: 12.0, bytes: 147 });
    assert_eq!(merged.failed.err_counts, prior_errors);
}

#[test]
fn peer_queue_rollup_sums_current_and_average_but_uses_one_peer_for_the_peak() {
    let mut north = peer(3, 2.0, Vec::new());
    north.queued.curr = QStat { bytes: 20.0, count: 2.0 };
    north.queued.avg = QStat { bytes: 11.0, count: 1.5 };
    north.queued.max = QStat { bytes: 600.0, count: 5.0 };
    let mut south = peer(1, 7.0, Vec::new());
    south.queued.curr = QStat { bytes: 80.0, count: 4.0 };
    south.queued.avg = QStat { bytes: 8.0, count: 0.5 };
    south.queued.max = QStat { bytes: 80.0, count: 7.0 };
    let mut tie = peer(1, 7.0, Vec::new());
    tie.queued.max = QStat { bytes: 950.0, count: 7.0 };

    let mut summary = admin_types::SRMetricsSummary::default();
    add_peer_metrics(&mut summary, &north);
    add_peer_metrics(&mut summary, &south);
    add_peer_metrics(&mut summary, &tie);
    assert_eq!((summary.queued.curr.bytes, summary.queued.curr.count), (100.0, 6.0));
    assert_eq!((summary.queued.avg.bytes, summary.queued.avg.count), (19.0, 2.0));
    assert_eq!((summary.queued.max.bytes, summary.queued.max.count), (80.0, 7.0));
    assert_eq!((summary.active_workers.curr, summary.active_workers.avg, summary.active_workers.max), (3, 4.5, 3));
    assert_eq!((summary.replica_count, summary.replica_size, summary.proxied.get_total), (9, 300, 12));
}
