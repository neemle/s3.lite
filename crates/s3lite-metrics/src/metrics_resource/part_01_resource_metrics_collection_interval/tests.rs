//! The bookkeeping of the resource metrics (current, maximum, average, cumulative values) and the way the reports of the
//! drives, interfaces, memory and CPU feed it.

use s3lite_service_core::cmd::AppState;
use s3lite_metrics_types::CPU_IDLE;
use s3lite_metrics_types::CPU_IO_WAIT;
use crate::CPU_LOAD1;
use crate::CPU_LOAD15;
use crate::CPU_LOAD15_PERC;
use crate::CPU_LOAD1_PERC;
use crate::CPU_LOAD5;
use crate::CPU_LOAD5_PERC;
use crate::CPU_NICE;
use crate::CPU_STEAL;
use s3lite_service_core::cmd::CPU_SUBSYSTEM;
use crate::CPU_SYSTEM;
use crate::CPU_USER;
use s3lite_service_core::cmd::DRIVE_SUBSYSTEM;
use std::time::Duration;
use std::collections::HashMap;
use crate::INTERFACE_RX_BYTES;
use crate::INTERFACE_RX_ERRORS;
use s3lite_service_core::cmd::INTERFACE_SUBSYSTEM;
use crate::INTERFACE_TX_BYTES;
use crate::INTERFACE_TX_ERRORS;
use s3lite_metrics_types::MEM_AVAILABLE;
use s3lite_metrics_types::MEM_BUFFERS;
use s3lite_metrics_types::MEM_CACHE;
use s3lite_metrics_types::MEM_FREE;
use s3lite_metrics_types::MEM_SHARED;
use s3lite_service_core::cmd::MEM_SUBSYSTEM;
use s3lite_metrics_types::MEM_USED;
use s3lite_metrics_types::MEM_USED_PERC;
use s3lite_service_core::cmd::MetricName;
use s3lite_service_core::cmd::MetricSubsystem;
use crate::PERC_UTIL;
use crate::READS_AWAIT;
use crate::READS_KB_PER_SEC;
use crate::READS_PER_SEC;
use s3lite_service_core::cmd::RealtimeMetrics;
use s3lite_service_core::cmd::ResourceMetric;
use std::time::SystemTime;
use crate::TOTAL_METRIC;
use crate::USED_BYTES;
use crate::WRITES_AWAIT;
use crate::WRITES_PER_SEC;
use s3lite_admin_types as admin_types;
use s3lite_metrics_types::get_resource_key;
use crate::update_drive_io_stats;
use crate::update_resource_metrics;
fn tele() -> &'static TeleState {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    &app.tele
}

fn labelled(name: &str, value: &str) -> HashMap<String, String> {
    HashMap::from([(name.to_string(), value.to_string())])
}

fn metric_of(tele: &TeleState, subsystem: &MetricSubsystem, name: &MetricName, labels: &HashMap<String, String>) -> ResourceMetric {
    tele.resource_metrics_map.read()[subsystem][&get_resource_key(name, labels)].clone()
}

fn has_metric(tele: &TeleState, subsystem: &MetricSubsystem, name: &MetricName) -> bool {
    tele.resource_metrics_map.read().get(subsystem).is_some_and(|metrics| metrics.values().any(|metric| &metric.name == name))
}

fn io_counters(reads: u64, read_sectors: u64, read_ticks: u64, total_ticks: u64) -> admin_types::DiskIOStats {
    admin_types::DiskIOStats { read_i_os: reads, read_sectors, read_ticks, total_ticks, ..Default::default() }
}

#[test]
fn a_resource_is_keyed_by_its_name_and_its_label_values() {
    assert_eq!(get_resource_key(&READS_PER_SEC, &labelled("drive", "/mnt/d1")), "reads_per_sec_/mnt/d1");
    assert_eq!(get_resource_key(&CPU_IDLE, &HashMap::new()), "idle_");
}

#[test]
fn values_of_a_cycle_are_summed_averaged_and_their_maximum_kept() {
    let tele = tele();
    let labels = labelled("drive", "d1");
    for value in [10.0, 30.0, 20.0] {
        update_resource_metrics(tele, (DRIVE_SUBSYSTEM, READS_PER_SEC), value, &labels, false);
    }
    let metric = metric_of(tele, &DRIVE_SUBSYSTEM, &READS_PER_SEC, &labels);
    assert_eq!((metric.current, metric.max, metric.sum, metric.count, metric.avg), (20.0, 30.0, 60.0, 3, 20.0));
    assert_eq!(metric.labels, labels);
}

#[test]
fn a_cumulative_value_is_taken_as_the_difference_to_the_previous_one() {
    let tele = tele();
    let labels = labelled("interface", "eth0");
    for total in [100.0, 160.0, 400.0, 430.0] {
        update_resource_metrics(tele, (INTERFACE_SUBSYSTEM, INTERFACE_RX_BYTES), total, &labels, true);
    }
    let metric = metric_of(tele, &INTERFACE_SUBSYSTEM, &INTERFACE_RX_BYTES, &labels);
    assert_eq!((metric.current, metric.cumulative, metric.sum, metric.count), (30.0, 430.0, 430.0, 4));
    assert_eq!(metric.max, 240.0, "the largest difference, not the largest total");
}

#[test]
fn the_metrics_of_one_name_with_different_labels_are_kept_apart() {
    let tele = tele();
    update_resource_metrics(tele, (DRIVE_SUBSYSTEM, USED_BYTES), 5.0, &labelled("drive", "d1"), false);
    update_resource_metrics(tele, (DRIVE_SUBSYSTEM, USED_BYTES), 7.0, &labelled("drive", "d2"), false);
    assert_eq!(metric_of(tele, &DRIVE_SUBSYSTEM, &USED_BYTES, &labelled("drive", "d1")).current, 5.0);
    assert_eq!(metric_of(tele, &DRIVE_SUBSYSTEM, &USED_BYTES, &labelled("drive", "d2")).current, 7.0);
}

#[test]
fn the_activity_of_a_drive_is_stored_per_second_since_the_previous_refresh() {
    let tele = tele();
    *tele.last_drive_stats_refresh.write() = SystemTime::now() - Duration::from_secs(10);
    let labels = labelled("drive", "d1");
    update_drive_io_stats(tele, io_counters(1_100, 4_096, 500, 5_000), io_counters(1_000, 2_048, 0, 0), &labels);
    let value = |name: &MetricName| metric_of(tele, &DRIVE_SUBSYSTEM, name, &labels).current;
    let near = |actual: f64, expected: f64| (actual - expected).abs() < expected * 0.02 + 0.001;
    assert!(near(value(&READS_PER_SEC), 10.0), "{}", value(&READS_PER_SEC));
    assert!(near(value(&READS_KB_PER_SEC), 2_048.0 * 512.0 / 1024.0 / 10.0), "{}", value(&READS_KB_PER_SEC));
    assert_eq!(value(&READS_AWAIT), 5.0);
    assert_eq!(value(&WRITES_PER_SEC), 0.0);
    assert_eq!(value(&WRITES_AWAIT), 0.0, "no write ran");
    assert!(near(value(&PERC_UTIL), 50.0), "{}", value(&PERC_UTIL));
}

#[test]
fn a_refresh_that_is_not_in_the_past_updates_nothing() {
    let tele = tele();
    *tele.last_drive_stats_refresh.write() = SystemTime::now() + Duration::from_secs(60);
    update_drive_io_stats(tele, io_counters(10, 10, 10, 10), io_counters(0, 0, 0, 0), &labelled("drive", "d1"));
    assert!(tele.resource_metrics_map.read().is_empty());
}

fn realtime_with_drives(drives: &[(&str, admin_types::DiskIOStats)]) -> RealtimeMetrics {
    let mut realtime = RealtimeMetrics::default();
    for (drive, io_stats) in drives {
        realtime.realtime_metrics.by_disk.insert(drive.to_string(), admin_types::DiskMetric { io_stats: io_stats.clone(), ..Default::default() });
    }
    realtime
}

#[test]
fn the_first_report_of_a_drive_is_only_remembered_and_the_next_one_is_compared_with_it() {
    let tele = tele();
    *tele.last_drive_stats_refresh.write() = SystemTime::now() - Duration::from_secs(10);
    update_drive_io_metrics(tele, &realtime_with_drives(&[("d1", io_counters(1_000, 0, 0, 0))]));
    assert!(tele.resource_metrics_map.read().is_empty(), "nothing to compare with yet");
    assert_eq!(tele.latest_drive_stats.read()["d1"].read_i_os, 1_000);
    *tele.last_drive_stats_refresh.write() = SystemTime::now() - Duration::from_secs(10);
    update_drive_io_metrics(tele, &realtime_with_drives(&[("d1", io_counters(1_200, 0, 0, 0)), ("d2", io_counters(5, 0, 0, 0))]));
    assert!(has_metric(tele, &DRIVE_SUBSYSTEM, &READS_PER_SEC));
    let reads = metric_of(tele, &DRIVE_SUBSYSTEM, &READS_PER_SEC, &labelled("drive", "d1")).current;
    assert!((reads - 20.0).abs() < 0.5, "{reads}");
    assert!(!tele.resource_metrics_map.read()[&DRIVE_SUBSYSTEM].contains_key(&get_resource_key(&READS_PER_SEC, &labelled("drive", "d2"))), "d2 appeared with this report");
}

fn net_metrics(name: &str) -> admin_types::NetMetrics {
    let mut net = admin_types::NetMetrics::default();
    net.net_stats.name = name.to_string();
    net.net_stats.rx_bytes = 1_000;
    net.net_stats.rx_errors = 2;
    net.net_stats.tx_bytes = 3_000;
    net.net_stats.tx_errors = 4;
    net
}

#[test]
fn an_interface_report_feeds_the_four_cumulative_counters() {
    let tele = tele();
    let updater = ResourceUpdater { tele };
    updater.net(&net_metrics("eth0"));
    let labels = labelled("interface", "eth0");
    for (name, expected) in [(INTERFACE_RX_BYTES, 1_000.0), (INTERFACE_RX_ERRORS, 2.0), (INTERFACE_TX_BYTES, 3_000.0), (INTERFACE_TX_ERRORS, 4.0)] {
        let metric = metric_of(tele, &INTERFACE_SUBSYSTEM, &name, &labels);
        assert_eq!((metric.current, metric.cumulative), (expected, expected), "{name}");
    }
}

#[test]
fn a_report_of_an_unnamed_interface_is_ignored() {
    let tele = tele();
    ResourceUpdater { tele }.net(&net_metrics(""));
    assert!(tele.resource_metrics_map.read().is_empty());
}

fn mem_metrics(addr: &str) -> admin_types::MemMetrics {
    let mut mem = admin_types::MemMetrics::default();
    mem.info.node_common.addr = addr.to_string();
    mem.info.total = 8_000;
    mem.info.used = 2_000;
    mem.info.free = 3_000;
    mem.info.shared = 100;
    mem.info.buffers = 200;
    mem.info.cache = 300;
    mem.info.available = 5_000;
    mem
}

#[test]
fn a_memory_report_gives_the_amounts_and_the_used_percentage() {
    let tele = tele();
    ResourceUpdater { tele }.mem(&mem_metrics("node-1:9000"));
    let current = |name: &str| metric_of(tele, &MEM_SUBSYSTEM, &Cow::Owned(name.to_string()), &HashMap::new()).current;
    assert_eq!(current("total"), 8_000.0);
    assert_eq!(current(MEM_USED), 2_000.0);
    assert_eq!(current(MEM_USED_PERC), 25.0);
    assert_eq!((current(MEM_FREE), current(MEM_SHARED), current(MEM_BUFFERS), current(MEM_CACHE), current(MEM_AVAILABLE)), (3_000.0, 100.0, 200.0, 300.0, 5_000.0));
}

#[test]
fn a_memory_report_of_no_node_is_ignored() {
    let tele = tele();
    ResourceUpdater { tele }.mem(&mem_metrics(""));
    assert!(tele.resource_metrics_map.read().is_empty());
}

fn cpu_metrics(times: bool, load: bool, cpu_count: i32) -> admin_types::CPUMetrics {
    let times_stat = times.then(|| admin_types::TimesStat { user: 20.0, system: 10.0, idle: 60.0, iowait: 5.0, nice: 3.0, steal: 2.0, ..Default::default() });
    let load_stat = load.then(|| admin_types::AvgStat { load1: 2.0, load5: 1.0, load15: 0.5 });
    admin_types::CPUMetrics { times_stat, load_stat, cpu_count, ..Default::default() }
}

#[test]
fn a_cpu_report_gives_the_shares_of_the_times_and_the_load_with_its_percentage() {
    let tele = tele();
    ResourceUpdater { tele }.cpu(&cpu_metrics(true, true, 4));
    let current = |name: &MetricName| metric_of(tele, &CPU_SUBSYSTEM, name, &HashMap::new()).current;
    assert_eq!((current(&CPU_USER), current(&CPU_SYSTEM), current(&CPU_IDLE), current(&CPU_IO_WAIT), current(&CPU_NICE), current(&CPU_STEAL)), (20.0, 10.0, 60.0, 5.0, 3.0, 2.0));
    assert_eq!((current(&CPU_LOAD1), current(&CPU_LOAD5), current(&CPU_LOAD15)), (2.0, 1.0, 0.5));
    assert_eq!((current(&CPU_LOAD1_PERC), current(&CPU_LOAD5_PERC), current(&CPU_LOAD15_PERC)), (50.0, 25.0, 12.5));
}

#[test]
fn a_cpu_report_without_load_has_no_load_and_one_without_a_cpu_count_has_no_percentage() {
    let tele = tele();
    ResourceUpdater { tele }.cpu(&cpu_metrics(true, false, 4));
    assert!(has_metric(tele, &CPU_SUBSYSTEM, &CPU_USER));
    assert!(!has_metric(tele, &CPU_SUBSYSTEM, &CPU_LOAD1));
    ResourceUpdater { tele }.cpu(&cpu_metrics(false, true, 0));
    assert!(has_metric(tele, &CPU_SUBSYSTEM, &CPU_LOAD1));
    assert!(!has_metric(tele, &CPU_SUBSYSTEM, &CPU_LOAD1_PERC));
}

#[test]
fn every_resource_metric_has_a_help_text_with_its_interval() {
    let help = resource_metrics_help("60s");
    assert_eq!(help.len(), 4 + 8 + 11 + 12);
    assert_eq!(help[&INTERFACE_RX_BYTES], "Bytes received on the interface in 60s");
    assert_eq!(help[&READS_PER_SEC], "Reads per second on a drive");
    assert_eq!(help[&CPU_LOAD15_PERC], "CPU load average 15min (percentage)");
    assert_eq!(help[&TOTAL_METRIC], "Total memory on the node");
}

#[test]
fn the_wait_of_a_write_is_the_time_it_took_per_write() {
    let tele = tele();
    *tele.last_drive_stats_refresh.write() = SystemTime::now() - Duration::from_secs(10);
    let labels = labelled("drive", "d1");
    let latest = admin_types::DiskIOStats::default();
    update_drive_io_stats(tele, admin_types::DiskIOStats { write_i_os: 50, write_ticks: 200, write_sectors: 1_024, ..Default::default() }, latest, &labels);
    assert_eq!(metric_of(tele, &DRIVE_SUBSYSTEM, &WRITES_AWAIT, &labels).current, 4.0);
    let per_second = metric_of(tele, &DRIVE_SUBSYSTEM, &WRITES_PER_SEC, &labels).current;
    assert!((per_second - 5.0).abs() < 0.2, "{per_second}");
}

#[test]
fn a_resource_with_several_labels_is_keyed_by_all_their_values() {
    let labels = HashMap::from([("drive".to_string(), "d1".to_string()), ("node".to_string(), "n1".to_string())]);
    let key = get_resource_key(&READS_PER_SEC, &labels);
    assert!(key == "reads_per_sec_d1_n1" || key == "reads_per_sec_n1_d1", "{key}");
}
