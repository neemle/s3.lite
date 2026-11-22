//! The v3 collectors over canned caches: what they report for the values a cache holds and what they leave out when a
//! cache cannot be loaded or has nothing yet. The values of a running node are the business of the scrape tests.
use s3lite_service_core::cmd::AppState;
use std::sync::Arc;
use s3lite_types::cmd::BucketUsageInfo;
use s3lite_service_core::cmd::CPU_IDLE;
use s3lite_service_core::cmd::CPU_SUBSYSTEM;
use s3lite_types::cmd::DataUsageInfo;
use s3lite_service_core::cmd::DriveIOStatMetrics;
use std::time::Duration;
use std::collections::HashMap;
use s3lite_types::reloc::erasure::HealthResult;
use s3lite_types::reloc::erasure::HealthResultESHealth;
use s3lite_service_core::cmd::MetricValues;
use s3lite_service_core::cmd::MetricsCache;
use s3lite_service_core::cmd::NodesOnline;
use s3lite_service_core::cmd::StorageMetrics;
use anyhow::anyhow;
use crate::load_bucket_replication_metrics;
use crate::load_cluster_config_metrics;
use crate::load_cluster_erasure_set_metrics;
use crate::load_cluster_notification_metrics;
use crate::load_cluster_scanner_metrics;
use crate::load_cluster_usage_bucket_metrics;
use crate::load_cluster_usage_object_metrics;
use s3lite_service_core::cmd::load_cpu_metrics;
use s3lite_service_core::cmd::load_drive_metrics;
use s3lite_service_core::cmd::load_ilm_metrics;
use s3lite_service_core::cmd::load_memory_metrics;
use crate::load_proc_io_metrics;
use crate::load_proc_stat_metrics;
use crate::new_metric_groups;
use s3lite_service_core::cmd::new_metric_values;
use s3lite_service_core::cmd::update_resource_metrics;
use s3lite_admin_types as admin_types;
use s3lite_service_core::cmd::proc_self;
use s3lite_kernel::domain::kernel::cachevalue;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;

fn fixed<T: Clone + Send + Sync + 'static>(value: T) -> Arc<cachevalue::Cache<T>> {
    cachevalue::new_from_func(Duration::from_secs(60), cachevalue::Opts::default(), Arc::new(move || Ok(value.clone())))
}

fn failing<T: Clone + Send + Sync + 'static>() -> Arc<cachevalue::Cache<T>> {
    cachevalue::new_from_func(Duration::from_secs(60), cachevalue::Opts::default(), Arc::new(|| Err(anyhow!("the backend is down"))))
}

/// A cache of default values; a test replaces what it is about.
fn blank_cache() -> MetricsCache {
    MetricsCache {
        data_usage_info: fixed(DataUsageInfo::default()),
        eset_health_result: fixed(HealthResult::default()),
        drive_metrics: fixed(StorageMetrics::default()),
        memory_metrics: fixed(admin_types::MemInfo::default()),
        cpu_metrics: fixed(admin_types::CPUMetrics::default()),
        cluster_drive_metrics: fixed(StorageMetrics::default()),
        nodes_up_down: fixed(NodesOnline::default()),
    }
}

/// The values a loader of the group at `path` fills: the descriptors of the group.
fn group_values(path: &str) -> MetricValues {
    let collection = new_metric_groups(app());
    let path = collection.collector_paths.iter().find(|candidate| candidate.0 == path).copied().expect("a group at the path");
    let group = collection.mg_map.get(&path).or_else(|| collection.bucket_mg_map.get(&path)).expect("the group");
    new_metric_values(group.descriptor_map.clone())
}

fn values(metrics: &MetricValues, name: &str) -> Vec<f64> {
    metrics.values.get(name).map(|samples| samples.iter().map(|sample| sample.value).collect()).unwrap_or_default()
}

fn app() -> &'static AppState {
    Box::leak(Box::new(AppState::new()))
}

fn usage_of(bucket: &str, size: u64) -> DataUsageInfo {
    let mut info = DataUsageInfo { last_update: Timestamp::now() - Duration::from_secs(5), ..Default::default() };
    info.buckets_usage.insert(bucket.to_string(), BucketUsageInfo { size, objects_count: 2, versions_count: 3, object_sizes_histogram: HashMap::from([("LESS_THAN_1024_B".to_string(), 2)]), ..Default::default() });
    info
}

#[test]
fn a_memory_cache_that_cannot_be_loaded_is_the_error_of_the_scrape() {
    let cache = MetricsCache { memory_metrics: failing(), ..blank_cache() };
    let mut metrics = group_values("/system/memory");
    let error = load_memory_metrics(&Ctx::background(), &mut metrics, &cache).unwrap_err();
    assert_eq!(error.to_string(), "the backend is down");
}

#[test]
fn the_memory_of_the_node_is_reported_with_the_share_in_use() {
    let mut info = admin_types::MemInfo { total: 8_000, used: 2_000, free: 3_000, available: 5_000, shared: 1, cache: 2, buffers: 3, ..Default::default() };
    info.node_common.addr = "node-1".to_string();
    let cache = MetricsCache { memory_metrics: fixed(info), ..blank_cache() };
    let mut metrics = group_values("/system/memory");
    load_memory_metrics(&Ctx::background(), &mut metrics, &cache).unwrap();
    assert_eq!((values(&metrics, "total"), values(&metrics, "used"), values(&metrics, "used_perc"), values(&metrics, "free"), values(&metrics, "available")), (vec![8_000.0], vec![2_000.0], vec![25.0], vec![3_000.0], vec![5_000.0]));
}

#[test]
fn the_usage_of_the_cluster_is_left_out_when_the_scan_cannot_be_read_or_has_not_run_yet() {
    for cache in [MetricsCache { data_usage_info: failing(), ..blank_cache() }, blank_cache()] {
        let mut metrics = group_values("/cluster/usage/objects");
        load_cluster_usage_object_metrics(&Ctx::background(), &mut metrics, &cache).unwrap();
        assert!(metrics.values.is_empty());
    }
}

#[test]
fn the_usage_of_the_cluster_is_the_sum_of_its_buckets() {
    let cache = MetricsCache { data_usage_info: fixed(usage_of("alpha", 700)), ..blank_cache() };
    let mut metrics = group_values("/cluster/usage/objects");
    load_cluster_usage_object_metrics(&Ctx::background(), &mut metrics, &cache).unwrap();
    assert_eq!((values(&metrics, "total_bytes"), values(&metrics, "count"), values(&metrics, "buckets_count")), (vec![700.0], vec![2.0], vec![1.0]));
    let age = values(&metrics, "since_last_update_seconds")[0];
    assert!((5.0..30.0).contains(&age), "{age}");
    assert_eq!(metrics.values["size_distribution"][0].labels["range"], "LESS_THAN_1024_B");
}

#[test]
fn the_usage_of_the_buckets_is_left_out_when_the_scan_cannot_be_read_or_has_not_run_yet() {
    for cache in [MetricsCache { data_usage_info: failing(), ..blank_cache() }, blank_cache()] {
        let mut metrics = group_values("/cluster/usage/buckets");
        load_cluster_usage_bucket_metrics(app(), &Ctx::background(), &mut metrics, &cache).unwrap();
        assert!(metrics.values.is_empty());
    }
}

#[test]
fn the_scanner_reports_the_time_since_its_last_activity_only_when_the_usage_can_be_read() {
    let mut metrics = group_values("/scanner");
    let broken = MetricsCache { data_usage_info: failing(), ..blank_cache() };
    load_cluster_scanner_metrics(app(), &Ctx::background(), &mut metrics, &broken).unwrap();
    assert!(values(&metrics, "last_activity_seconds").is_empty());
    let working = MetricsCache { data_usage_info: fixed(usage_of("alpha", 1)), ..blank_cache() };
    load_cluster_scanner_metrics(app(), &Ctx::background(), &mut metrics, &working).unwrap();
    assert_eq!(values(&metrics, "last_activity_seconds").len(), 1);
}

#[test]
fn the_parity_of_the_cluster_is_left_out_when_its_storage_cannot_be_read() {
    let mut metrics = group_values("/cluster/config");
    let broken = MetricsCache { cluster_drive_metrics: failing(), ..blank_cache() };
    load_cluster_config_metrics(&Ctx::background(), &mut metrics, &broken).unwrap();
    assert!(metrics.values.is_empty());
    let mut storage = StorageMetrics::default();
    storage.storage_info.backend.standard_sc_parity = 2;
    storage.storage_info.backend.rrsc_parity = 1;
    let working = MetricsCache { cluster_drive_metrics: fixed(storage), ..blank_cache() };
    load_cluster_config_metrics(&Ctx::background(), &mut metrics, &working).unwrap();
    assert_eq!((values(&metrics, "standard_parity"), values(&metrics, "rrs_parity")), (vec![2.0], vec![1.0]));
}

#[test]
fn the_drives_of_the_node_are_left_out_when_their_storage_cannot_be_read() {
    let mut metrics = group_values("/system/drive");
    let broken = MetricsCache { drive_metrics: failing(), ..blank_cache() };
    load_drive_metrics(&Ctx::background(), &mut metrics, &broken).unwrap();
    assert!(metrics.values.is_empty());
}

#[test]
fn bucket_replication_reports_nothing_under_site_replication_and_when_the_usage_cannot_be_read() {
    let app = app();
    let broken = MetricsCache { data_usage_info: failing(), ..blank_cache() };
    let mut metrics = group_values("/bucket/replication");
    // Site replication on: the bucket replication metrics are those of the site, none are reported per bucket.
    *s3lite_site_repl::site_replication_system(app).enabled.write() = true;
    load_bucket_replication_metrics(app, &Ctx::background(), &mut metrics, &broken, &["alpha".to_string()]).unwrap();
    *s3lite_site_repl::site_replication_system(app).enabled.write() = false;
    load_bucket_replication_metrics(app, &Ctx::background(), &mut metrics, &broken, &["alpha".to_string()]).unwrap();
    assert!(metrics.values.is_empty());
}

fn disk(state: &str, healing: bool) -> admin_types::Disk {
    admin_types::Disk { drive_path: "/mnt/d1".to_string(), state: state.to_string(), healing, used_space: 40, available_space: 60, total_space: 100, used_inodes: 5, free_inodes: 15, pool_index: 1, set_index: 2, disk_index: 3, ..Default::default() }
}

fn drive_labels() -> Vec<&'static str> {
    vec!["drive", "/mnt/d1", "pool_index", "1", "set_index", "2", "drive_index", "3"]
}

fn drive_descriptors() -> MetricValues {
    group_values("/system/drive")
}

#[test]
fn a_drive_is_online_healing_or_offline() {
    for (state, healing, expected) in [("ok", false, vec![1.0]), ("ok", true, vec![2.0]), ("offline", false, Vec::new()), ("offline", true, vec![2.0])] {
        let mut metrics = drive_descriptors();
        metrics.set_drive_basic_metrics(&disk(state, healing), &drive_labels());
        assert_eq!(values(&metrics, "health"), expected, "{state} healing={healing}");
    }
}

#[test]
fn the_capacity_and_the_inodes_of_a_drive_are_reported() {
    let mut metrics = drive_descriptors();
    metrics.set_drive_basic_metrics(&disk("ok", false), &drive_labels());
    assert_eq!((values(&metrics, "used_bytes"), values(&metrics, "free_bytes"), values(&metrics, "total_bytes")), (vec![40.0], vec![60.0], vec![100.0]));
    assert_eq!((values(&metrics, "used_inodes"), values(&metrics, "free_inodes"), values(&metrics, "total_inodes")), (vec![5.0], vec![15.0], vec![20.0]));
}

#[test]
fn the_error_counters_and_the_latencies_of_a_drive_are_reported_when_it_has_them() {
    let counters = admin_types::DiskMetrics {
        total_errors_availability: 9,
        total_errors_timeout: 4,
        total_waiting: 2,
        last_minute: HashMap::from([("ReadAll".to_string(), admin_types::TimedAction { count: 2, acc_time: 6_000, ..Default::default() })]),
        ..Default::default()
    };
    let mut with_counters = disk("ok", false);
    with_counters.metrics = Some(counters);
    let mut metrics = group_values("/system/drive");
    metrics.set_drive_api_metrics(&with_counters, &drive_labels());
    assert_eq!((values(&metrics, "timeout_errors_total"), values(&metrics, "io_errors_total"), values(&metrics, "availability_errors_total"), values(&metrics, "waiting_io")), (vec![4.0], vec![5.0], vec![9.0], vec![2.0]));
    let latency = &metrics.values["api_latency_micros"][0];
    assert_eq!((latency.value, latency.labels["api"].as_str(), latency.labels["drive"].as_str()), (3.0, "storage.ReadAll", "/mnt/d1"));
    let mut without = group_values("/system/drive");
    without.set_drive_api_metrics(&disk("ok", false), &drive_labels());
    assert!(without.values.is_empty());
}

#[test]
fn the_io_of_a_drive_is_reported_per_second_and_the_waits_only_when_there_was_io() {
    let mut metrics = group_values("/system/drive");
    let busy = DriveIOStatMetrics { reads_per_sec: 10.0, reads_kb_per_sec: 20.0, reads_await: 3.0, writes_per_sec: 4.0, writes_kb_per_sec: 8.0, writes_await: 5.0, perc_util: 50.0 };
    metrics.set_drive_io_stat_metrics(&busy, &drive_labels());
    assert_eq!((values(&metrics, "reads_per_sec"), values(&metrics, "reads_await"), values(&metrics, "writes_per_sec"), values(&metrics, "writes_await"), values(&metrics, "perc_util")), (vec![10.0], vec![3.0], vec![4.0], vec![5.0], vec![50.0]));
    let mut idle = group_values("/system/drive");
    idle.set_drive_io_stat_metrics(&DriveIOStatMetrics { reads_await: 3.0, writes_await: 5.0, ..Default::default() }, &drive_labels());
    assert!(values(&idle, "reads_await").is_empty() && values(&idle, "writes_await").is_empty());
}

#[test]
fn the_drives_of_the_node_are_reported_with_their_io_when_the_cache_has_it() {
    let mut storage = StorageMetrics { online_drives: 1, total_drives: 1, ..Default::default() };
    storage.storage_info.disks.push(disk("ok", false));
    storage.io_stats.insert("/mnt/d1".to_string(), DriveIOStatMetrics { reads_per_sec: 7.0, ..Default::default() });
    let cache = MetricsCache { drive_metrics: fixed(storage), ..blank_cache() };
    let mut metrics = group_values("/system/drive");
    load_drive_metrics(&Ctx::background(), &mut metrics, &cache).unwrap();
    assert_eq!((values(&metrics, "health"), values(&metrics, "reads_per_sec"), values(&metrics, "count"), values(&metrics, "online_count")), (vec![1.0], vec![7.0], vec![1.0], vec![1.0]));
    assert_eq!(metrics.values["health"][0].labels["drive_index"], "3");
}

#[test]
fn the_process_stat_is_reported_for_what_it_knows() {
    let mut metrics = group_values("/system/process");
    load_proc_stat_metrics(&proc_self::ProcStat { cpu_seconds: 1.5, resident_bytes: 100, virtual_bytes: 200, start_time: 1_700_000_000.0 }, &mut metrics);
    assert_eq!((values(&metrics, "cpu_total_seconds"), values(&metrics, "resident_memory_bytes"), values(&metrics, "virtual_memory_bytes"), values(&metrics, "start_time_seconds")), (vec![1.5], vec![100.0], vec![200.0], vec![1_700_000_000.0]));
    let mut unknown = group_values("/system/process");
    load_proc_stat_metrics(&proc_self::ProcStat::default(), &mut unknown);
    assert!(values(&unknown, "cpu_total_seconds").is_empty() && values(&unknown, "resident_memory_bytes").is_empty());
}

#[test]
fn the_process_io_is_reported_for_the_counters_that_moved() {
    let mut metrics = group_values("/system/process");
    load_proc_io_metrics(&proc_self::ProcIo { rchar: 1, wchar: 2, syscr: 3, syscw: 0, read_bytes: 5, write_bytes: 0 }, &mut metrics);
    assert_eq!((values(&metrics, "io_rchar_bytes"), values(&metrics, "io_wchar_bytes"), values(&metrics, "syscall_read_total"), values(&metrics, "io_read_bytes")), (vec![1.0], vec![2.0], vec![3.0], vec![5.0]));
    assert!(values(&metrics, "syscall_write_total").is_empty() && values(&metrics, "io_write_bytes").is_empty());
}

#[test]
fn the_cpu_load_and_the_shares_of_the_time_are_reported_in_percent() {
    let cpu = admin_types::CPUMetrics {
        times_stat: Some(admin_types::TimesStat { user: 20.0, system: 10.0, idle: 60.0, iowait: 5.0, nice: 3.0, steal: 2.0, ..Default::default() }),
        load_stat: Some(admin_types::AvgStat { load1: 2.0, load5: 1.0, load15: 0.5 }),
        cpu_count: 4,
        ..Default::default()
    };
    let cache = MetricsCache { cpu_metrics: fixed(cpu), ..blank_cache() };
    let mut metrics = group_values("/system/cpu");
    let tele = &app().tele;
    update_resource_metrics(tele, (CPU_SUBSYSTEM, CPU_IDLE), 42.126, &HashMap::new(), false);
    load_cpu_metrics(tele, &Ctx::background(), &mut metrics, &cache).unwrap();
    assert_eq!((values(&metrics, "load"), values(&metrics, "load_perc")), (vec![2.0], vec![50.0]));
    assert_eq!((values(&metrics, "user"), values(&metrics, "system"), values(&metrics, "nice"), values(&metrics, "steal")), (vec![20.0], vec![10.0], vec![3.0], vec![2.0]));
    assert_eq!(values(&metrics, "avg_idle"), vec![42.13], "the average of the collection loop, rounded to two places");
    assert!(values(&metrics, "avg_iowait").is_empty(), "the loop has not recorded the wait yet");
}

#[test]
fn a_cpu_without_load_or_times_reports_neither() {
    let mut metrics = group_values("/system/cpu");
    load_cpu_metrics(&app().tele, &Ctx::background(), &mut metrics, &blank_cache()).unwrap();
    assert!(metrics.values.is_empty());
}

fn set_health(pool: i32, healthy_drives: i32, healing_drives: i32) -> HealthResultESHealth {
    HealthResultESHealth { pool_id: pool, set_id: 0, healthy: healthy_drives >= 3, healthy_drives, healing_drives, read_quorum: 2, write_quorum: 3, ..Default::default() }
}

fn erasure_set_descriptors() -> MetricValues {
    group_values("/cluster/erasure-set")
}

fn erasure_set_sample(metrics: &MetricValues, name: &str, pool: &str) -> Option<f64> {
    metrics.values.get(name)?.iter().find(|sample| sample.labels["pool_id"] == pool).map(|sample| sample.value)
}

#[test]
fn an_erasure_set_without_the_drives_for_its_quorum_cannot_read_or_write() {
    let health = HealthResult { healthy: false, write_quorum: 3, es_health: vec![set_health(0, 4, 0), set_health(1, 1, 1), set_health(2, 2, 1)], ..Default::default() };
    let cache = MetricsCache { eset_health_result: fixed(health), ..blank_cache() };
    let mut metrics = erasure_set_descriptors();
    load_cluster_erasure_set_metrics(&Ctx::background(), &mut metrics, &cache).unwrap();
    assert!(values(&metrics, "overall_health").is_empty(), "an unhealthy cluster reports 0, which is not exported");
    assert_eq!(erasure_set_sample(&metrics, "read_health", "0"), Some(1.0));
    assert_eq!(erasure_set_sample(&metrics, "read_health", "1"), None, "one drive of the two needed to read");
    assert_eq!(erasure_set_sample(&metrics, "read_health", "2"), Some(1.0));
    assert_eq!(erasure_set_sample(&metrics, "write_health", "1"), None, "one drive and one healing of the three needed to write");
    assert_eq!(erasure_set_sample(&metrics, "write_health", "2"), Some(1.0), "two drives and one healing make the three");
    assert_eq!(erasure_set_sample(&metrics, "write_tolerance", "0"), Some(1.0));
    assert_eq!(erasure_set_sample(&metrics, "read_tolerance", "2"), None, "no spare drive");
    assert_eq!(erasure_set_sample(&metrics, "healing_drives_count", "2"), Some(1.0));
}

#[test]
fn the_lifecycle_group_reports_the_incomplete_expiries_by_reason_and_the_queues_when_they_exist() {
    let app = app();
    app.ilm.ilm_incomplete.add("locked");
    app.ilm.ilm_incomplete.add("locked");
    app.ilm.ilm_incomplete.add("budget");
    let mut metrics = group_values("/ilm");
    load_ilm_metrics(app, &Ctx::background(), &mut metrics, &blank_cache()).unwrap();
    let reasons: HashMap<&str, f64> = metrics.values["expiry_incomplete_total"].iter().map(|sample| (sample.labels["reason"].as_str(), sample.value)).collect();
    assert_eq!(reasons, HashMap::from([("locked", 2.0), ("budget", 1.0)]));
    assert!(values(&metrics, "expiry_pending_tasks").is_empty(), "no expiry state is up");
}

#[test]
fn a_node_without_event_notifier_and_without_replication_has_no_notification_and_no_replication_metrics() {
    let app = app();
    let mut metrics = group_values("/notification");
    load_cluster_notification_metrics(app, &Ctx::background(), &mut metrics, &blank_cache()).unwrap();
    assert!(metrics.values.is_empty());
}
