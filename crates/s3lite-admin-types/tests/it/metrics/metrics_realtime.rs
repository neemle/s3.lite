use s3lite_admin_types::*;
use s3lite_time::Timestamp;
use s3lite_admin_types::{AvgStat, TimesStat};
use std::collections::HashMap;
use std::time::{Duration, SystemTime};
use crate::metrics::metrics_merge::{disk_metric, rpc};

#[test]
fn rpc_metrics_merge_recursively_by_destination_and_caller() {
    let t1 = SystemTime::UNIX_EPOCH + Duration::from_secs(100);
    let t2 = SystemTime::UNIX_EPOCH + Duration::from_secs(200);
    let mut rpc_metrics = rpc(t1, 1, t1, 1.0, 5.0);
    rpc_metrics.by_destination.insert("d".into(), rpc(t1, 1, t1, 1.0, 1.0));
    let mut other_rpc_metrics = rpc(t2, 2, t2, 2.0, 3.0);
    other_rpc_metrics.by_destination.insert("d".into(), rpc(t2, 2, t2, 2.0, 2.0));
    other_rpc_metrics.by_caller.insert("c".into(), rpc(t2, 5, t2, 9.0, 9.0));
    rpc_metrics.merge(&other_rpc_metrics);
    assert_eq!((rpc_metrics.connected, rpc_metrics.disconnected, rpc_metrics.reconnect_count, rpc_metrics.out_queue), (3, 2, 4, 18));
    assert_eq!((rpc_metrics.outgoing_streams, rpc_metrics.incoming_streams, rpc_metrics.outgoing_bytes, rpc_metrics.incoming_bytes, rpc_metrics.outgoing_messages, rpc_metrics.incoming_messages), (6, 8, 10, 12, 14, 16));
    assert_eq!((rpc_metrics.collected_at, rpc_metrics.last_connect_time, rpc_metrics.last_pong_time), (t2, t2, t2));
    assert_eq!((rpc_metrics.last_ping_ms, rpc_metrics.max_ping_dur_ms), (2.0, 5.0));
    assert_eq!((rpc_metrics.by_destination["d"].connected, rpc_metrics.by_destination["d"].last_ping_ms, rpc_metrics.by_caller["c"].connected), (3, 2.0, 5));
    // an older report moves no clock and no ping, a larger maximum wins
    rpc_metrics.merge(&rpc(t1, 0, t1, 7.0, 8.0));
    assert_eq!((rpc_metrics.last_pong_time, rpc_metrics.last_ping_ms, rpc_metrics.max_ping_dur_ms), (t2, 2.0, 8.0));
    // the empty value is the Go zero time and survives the wire
    let zero = RPCMetrics::default();
    let text = serde_json::to_string(&zero).unwrap();
    assert!(text.contains("0001-01-01T00:00:00Z"), "{}", text);
    assert_eq!(serde_json::from_str::<RPCMetrics>(&text).unwrap().collected_at, zero.collected_at);
}

#[test]
fn runtime_metrics_merge_adds_values_and_histograms() {
    let hist = |counts: &[u64], buckets: &[f64]| Float64Histogram { counts: counts.to_vec(), buckets: buckets.to_vec() };
    let mut runtime_metrics = RuntimeMetrics { n: 1, ..Default::default() };
    runtime_metrics.uint_metrics.insert("gc".into(), 1);
    runtime_metrics.float_metrics.insert("pause".into(), 0.5);
    let mut other_runtime_metrics = RuntimeMetrics { n: 2, ..Default::default() };
    other_runtime_metrics.uint_metrics.insert("gc".into(), 4);
    other_runtime_metrics.uint_metrics.insert("heap".into(), 9);
    other_runtime_metrics.float_metrics.insert("pause".into(), 0.25);
    other_runtime_metrics.hist_metrics.insert("lat".into(), hist(&[1, 2], &[0.0, 1.0, 2.0]));
    runtime_metrics.merge(&other_runtime_metrics);
    assert_eq!((runtime_metrics.uint_metrics["gc"], runtime_metrics.uint_metrics["heap"], runtime_metrics.float_metrics["pause"], runtime_metrics.n), (5, 9, 0.75, 3));
    assert_eq!(runtime_metrics.hist_metrics["lat"].counts, vec![1, 2]); // first one is taken as is
    runtime_metrics.merge(&other_runtime_metrics);
    assert_eq!(runtime_metrics.hist_metrics["lat"].counts, vec![2, 4]);
    // histograms with different buckets are not added
    let mut third_runtime_metrics = RuntimeMetrics::default();
    third_runtime_metrics.hist_metrics.insert("lat".into(), hist(&[7], &[0.0, 9.0]));
    runtime_metrics.merge(&third_runtime_metrics);
    assert_eq!(runtime_metrics.hist_metrics["lat"].counts, vec![2, 4]);
    let wire = serde_json::to_string(&runtime_metrics).unwrap();
    assert!(wire.find("\"gc\"").unwrap() < wire.find("\"heap\"").unwrap(), "{}", wire);
}

fn base_realtime_metrics() -> RealtimeMetrics {
    let mut realtime_metrics = RealtimeMetrics { hosts: vec!["h1".into()], errors: vec!["e1".into()], ..Default::default() };
    realtime_metrics.aggregated.disk = Some(disk_metric("2024-01-01T00:00:00Z", 1, 1, 1));
    realtime_metrics.by_disk.insert("sda".into(), disk_metric("2024-01-01T00:00:00Z", 1, 1, 1));
    realtime_metrics
}

fn other_realtime_metrics() -> RealtimeMetrics {
    let mut other_realtime_metrics = RealtimeMetrics { hosts: vec!["h2".into()], errors: vec!["e2".into()], final_: true, ..Default::default() };
    other_realtime_metrics.aggregated.disk = Some(disk_metric("2024-01-02T00:00:00Z", 2, 2, 2));
    other_realtime_metrics.aggregated.scanner = Some(ScannerMetrics { current_cycle: 3, ..Default::default() });
    other_realtime_metrics.aggregated.os = Some(OSMetrics::default());
    other_realtime_metrics.aggregated.batch_jobs = Some(BatchJobMetrics::default());
    other_realtime_metrics.aggregated.site_resync = Some(SiteResyncMetrics::default());
    other_realtime_metrics.aggregated.net = Some(NetMetrics { net_stats: NetDevLine { rx_bytes: 4, ..Default::default() }, ..Default::default() });
    other_realtime_metrics.aggregated.mem = Some(MemMetrics::default());
    other_realtime_metrics.aggregated.cpu = Some(CPUMetrics { cpu_count: 2, ..Default::default() });
    other_realtime_metrics.aggregated.rpc = Some(RPCMetrics { connected: 6, ..Default::default() });
    other_realtime_metrics.aggregated.go = Some(RuntimeMetrics { n: 1, ..Default::default() });
    other_realtime_metrics.by_host.insert("h2".into(), Metrics::default());
    other_realtime_metrics.by_disk.insert("sda".into(), disk_metric("2024-01-02T00:00:00Z", 1, 5, 5));
    other_realtime_metrics.by_disk.insert("sdb".into(), disk_metric("2024-01-02T00:00:00Z", 1, 5, 5));
    other_realtime_metrics
}

fn assert_realtime_merged(realtime_metrics: &RealtimeMetrics) {
    assert_eq!((realtime_metrics.hosts.len(), realtime_metrics.errors.len(), realtime_metrics.final_), (2, 2, true));
    let agg = &realtime_metrics.aggregated;
    assert_eq!(agg.disk.as_ref().unwrap().n_disks, 3);
    assert_eq!(agg.scanner.as_ref().unwrap().current_cycle, 3);
    assert_eq!((agg.net.as_ref().unwrap().net_stats.rx_bytes, agg.cpu.as_ref().unwrap().cpu_count, agg.rpc.as_ref().unwrap().connected, agg.go.as_ref().unwrap().n), (4, 2, 6, 1));
    assert!(agg.os.is_some() && agg.batch_jobs.is_some() && agg.site_resync.is_some() && agg.mem.is_some());
    assert_eq!(realtime_metrics.by_disk["sda"].n_disks, 2);
    assert_eq!(realtime_metrics.by_disk["sdb"].n_disks, 1);
    assert!(realtime_metrics.by_host.contains_key("h2"));
}

#[test]
fn realtime_metrics_merge_everything() {
    let mut realtime_metrics = base_realtime_metrics();
    let other_realtime_metrics = other_realtime_metrics();
    let before = realtime_metrics.clone().aggregated.disk.unwrap().n_disks;
    realtime_metrics.merge(&RealtimeMetrics::default()); // sections the other side does not have are kept
    assert_eq!(realtime_metrics.aggregated.disk.as_ref().unwrap().n_disks, before);
    realtime_metrics.merge(&other_realtime_metrics);
    assert_realtime_merged(&realtime_metrics);
    // merging into existing sections combines them
    realtime_metrics.merge(&other_realtime_metrics);
    assert_eq!(realtime_metrics.aggregated.disk.as_ref().unwrap().n_disks, 5);
    assert_eq!(realtime_metrics.aggregated.rpc.as_ref().unwrap().connected, 12);
}
