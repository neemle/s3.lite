//! The realtime metrics report: its JSON form (the one of the reference server, with the outer `aggregated` and `by_host`
//! winning over the embedded ones), what merging reports does and the report of the batch jobs.
use super::*;

fn at(seconds: i64) -> Timestamp {
    Timestamp::from_unix(seconds, 0).unwrap()
}

fn job(id: &str, updated: i64, objects: i64) -> BatchJobStatusMetric {
    let replicate = admin_types::ReplicateInfo { bucket: "src".to_string(), objects, ..Default::default() };
    BatchJobStatusMetric { job_metric: admin_types::JobMetric { job_id: id.to_string(), last_update: at(updated), replicate: Some(replicate), ..Default::default() }, ..Default::default() }
}

fn report(collected: i64, jobs: Vec<BatchJobStatusMetric>) -> BatchJobMetricsReport {
    BatchJobMetricsReport { collected_at: at(collected), jobs: jobs.into_iter().map(|status| (status.job_metric.job_id.clone(), status)).collect() }
}

fn realtime_with_jobs(jobs: BatchJobMetricsReport) -> RealtimeMetrics {
    let mut realtime = RealtimeMetrics::default();
    realtime.aggregated.batch_jobs = Some(jobs);
    realtime
}

#[test]
fn merging_nothing_changes_nothing() {
    let mut realtime = RealtimeMetrics::default();
    realtime.realtime_metrics.hosts.push("node-1".to_string());
    realtime.merge(None);
    assert_eq!(realtime.realtime_metrics.hosts, ["node-1"]);
}

#[test]
fn merging_collects_the_hosts_errors_and_the_metrics_by_host() {
    let mut local = RealtimeMetrics::default();
    local.realtime_metrics.hosts.push("node-1".to_string());
    local.by_host.insert("node-1".to_string(), RealtimeMetricGroups::default());
    let mut remote = RealtimeMetrics::default();
    remote.realtime_metrics.hosts.push("node-2".to_string());
    remote.realtime_metrics.errors.push("node-2: no nic".to_string());
    remote.by_host.insert("node-2".to_string(), RealtimeMetricGroups::default());
    local.merge(Some(&remote));
    assert_eq!(local.realtime_metrics.hosts, ["node-1", "node-2"]);
    assert_eq!(local.realtime_metrics.errors, ["node-2: no nic"]);
    let mut hosts: Vec<&String> = local.by_host.keys().collect();
    hosts.sort();
    assert_eq!(hosts, ["node-1", "node-2"]);
}

#[test]
fn merging_reports_of_batch_jobs_keeps_the_newest_status_of_each_job() {
    let mut local = realtime_with_jobs(report(100, vec![job("a", 10, 1), job("b", 30, 2)]));
    let remote = realtime_with_jobs(report(200, vec![job("a", 20, 5), job("b", 25, 9), job("c", 5, 3)]));
    local.merge(Some(&remote));
    let merged = local.aggregated.batch_jobs.as_ref().unwrap();
    assert_eq!(merged.collected_at, at(200), "the later collection");
    let objects = |id: &str| merged.jobs[id].job_metric.replicate.as_ref().unwrap().objects;
    assert_eq!((objects("a"), objects("b"), objects("c")), (5, 2, 3), "a: the newer status of the other node; b: the own, newer status; c: unknown so far");
}

#[test]
fn merging_a_report_of_batch_jobs_into_a_report_without_jobs_adopts_it() {
    let mut local = RealtimeMetrics::default();
    local.merge(Some(&realtime_with_jobs(report(50, vec![job("a", 10, 1)]))));
    let adopted = local.aggregated.batch_jobs.as_ref().unwrap();
    assert_eq!((adopted.collected_at, adopted.jobs.len()), (at(50), 1));
}

#[test]
fn an_older_collection_does_not_move_the_collection_time_back() {
    let mut local = realtime_with_jobs(report(300, vec![]));
    local.merge(Some(&realtime_with_jobs(report(100, vec![job("a", 10, 1)]))));
    assert_eq!(local.aggregated.batch_jobs.as_ref().unwrap().collected_at, at(300));
}

fn sample_report() -> RealtimeMetrics {
    let mut realtime = realtime_with_jobs(report(100, vec![job("b-job", 10, 2), job("a-job", 10, 1)]));
    realtime.realtime_metrics.hosts = vec!["node-1".to_string()];
    realtime.realtime_metrics.errors = vec!["oops".to_string()];
    realtime.realtime_metrics.final_ = true;
    realtime.realtime_metrics.by_disk.insert("d2".to_string(), admin_types::DiskMetric { n_disks: 1, ..Default::default() });
    realtime.realtime_metrics.by_disk.insert("d1".to_string(), admin_types::DiskMetric { n_disks: 1, ..Default::default() });
    realtime.by_host.insert("node-1".to_string(), RealtimeMetricGroups { metrics: Default::default(), batch_jobs: Some(report(100, vec![job("a-job", 10, 1)])) });
    realtime
}

#[test]
fn the_report_is_written_in_the_member_order_of_the_reference_server_with_sorted_maps() {
    let json = serde_json::to_string(&sample_report()).unwrap();
    let positions: Vec<usize> = ["\"errors\"", "\"hosts\"", "\"by_disk\"", "\"final\"", "\"aggregated\"", "\"by_host\""].iter().map(|member| json.find(member).unwrap_or_else(|| panic!("{member} in {json}"))).collect();
    assert!(positions.windows(2).all(|pair| pair[0] < pair[1]), "{json}");
    assert!(json.find("\"d1\"").unwrap() < json.find("\"d2\"").unwrap(), "the disks are sorted");
    assert!(json.find("\"a-job\"").unwrap() < json.find("\"b-job\"").unwrap(), "the jobs are sorted");
}

#[test]
fn empty_lists_and_maps_are_left_out_of_the_written_report() {
    let json = serde_json::to_string(&RealtimeMetrics::default()).unwrap();
    assert!(!json.contains("\"errors\"") && !json.contains("\"by_disk\"") && !json.contains("\"by_host\""), "{json}");
    assert!(json.contains("\"hosts\":[]"), "{json}");
}

#[test]
fn the_written_report_reads_back() {
    let json = serde_json::to_vec(&sample_report()).unwrap();
    let back: RealtimeMetrics = serde_json::from_slice(&json).unwrap();
    assert_eq!(back.realtime_metrics.hosts, ["node-1"]);
    assert_eq!(back.realtime_metrics.errors, ["oops"]);
    assert!(back.realtime_metrics.final_);
    assert_eq!(back.realtime_metrics.by_disk.len(), 2);
    assert_eq!(back.aggregated.batch_jobs.as_ref().unwrap().jobs.len(), 2);
    assert_eq!(back.by_host["node-1"].batch_jobs.as_ref().unwrap().jobs.len(), 1);
}

#[test]
fn members_the_reference_server_writes_as_null_read_as_empty() {
    let back: RealtimeMetrics = serde_json::from_str(r#"{"errors":null,"hosts":null,"by_disk":null,"final":null,"aggregated":null,"by_host":null}"#).unwrap();
    assert!(back.realtime_metrics.errors.is_empty() && back.realtime_metrics.hosts.is_empty() && back.realtime_metrics.by_disk.is_empty());
    assert!(!back.realtime_metrics.final_);
    assert!(back.by_host.is_empty() && back.aggregated.batch_jobs.is_none());
    let bare: RealtimeMetrics = serde_json::from_str("{}").unwrap();
    assert!(bare.realtime_metrics.hosts.is_empty());
}

#[test]
fn the_legacy_form_carries_the_batch_jobs_as_the_plain_metrics_of_the_jobs() {
    let legacy = sample_report().legacy();
    let jobs = legacy.aggregated.batch_jobs.as_ref().unwrap();
    assert_eq!(jobs.collected_at, at(100));
    assert_eq!(jobs.jobs["a-job"].replicate.as_ref().unwrap().objects, 1);
    assert_eq!(legacy.by_host["node-1"].batch_jobs.as_ref().unwrap().jobs.len(), 1);
    assert_eq!(legacy.hosts, ["node-1"]);
}

#[test]
fn the_legacy_form_of_a_report_without_hosts_or_jobs_has_neither() {
    let legacy = RealtimeMetrics::default().legacy();
    assert!(legacy.by_host.is_empty() && legacy.aggregated.batch_jobs.is_none());
}
