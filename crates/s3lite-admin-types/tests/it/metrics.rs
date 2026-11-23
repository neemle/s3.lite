//! Realtime metrics: bit masks, merge rules of every metric family, ordered maps and Go time encodings.
use s3lite_time::Timestamp;
use s3lite_admin_types::{AvgStat, TimesStat};
use s3lite_admin_types::info::{MemInfo, TimedAction};
use s3lite_admin_types::metrics::{
    BatchJobMetrics, CPUMetrics, DiskIOStats, DiskMetric, Float64Histogram, JobMetric, METRICS_ALL,
    METRICS_DISK, METRICS_NONE, METRICS_OS, METRICS_RUNTIME, METRICS_SCANNER, MemMetrics,
    MetricType, Metrics, NetMetrics, OSMetrics, RPCMetrics, RealtimeMetrics, RuntimeMetrics,
    ScannerMetrics, SiteResyncMetrics,
};
use s3lite_kernel::internal::net::NetDevLine;
use std::io;
use base64::Engine as _;
use std::collections::HashMap;
use std::time::{Duration, SystemTime};

fn at(text: &str) -> Timestamp {
    serde_json::from_str(&format!("\"{text}\"")).unwrap()
}

fn ta(count: u64, acc: u64, min: u64, max: u64, bytes: u64) -> TimedAction {
    TimedAction { count: count, acc_time: acc, min_time: min, max_time: max, bytes: bytes }
}

#[test]
fn metric_types_are_a_bit_mask() {
    let mut token = METRICS_SCANNER | METRICS_DISK;
    token |= METRICS_RUNTIME;
    assert!(token.includes(METRICS_DISK) && token.includes(METRICS_SCANNER | METRICS_RUNTIME) && !token.includes(METRICS_OS));
    assert_eq!(token & METRICS_DISK, METRICS_DISK);
    assert_eq!(MetricType::from(3), METRICS_SCANNER | METRICS_DISK);
    assert!(METRICS_ALL.includes(METRICS_RUNTIME) && METRICS_ALL.includes(METRICS_NONE));
    assert_eq!(serde_json::to_string(&METRICS_ALL).unwrap(), "1023");
}

#[test]
fn system_time_uses_the_go_time_encoding() {
    #[derive(serde::Serialize, serde::Deserialize, Debug, PartialEq)]
    struct Holder {
        #[serde(rename = "t", with = "s3lite_admin_types::go_systime")]
        system_time: SystemTime,
    }
    let holder = Holder { system_time: SystemTime::UNIX_EPOCH + Duration::from_secs(86_400) };
    let text = serde_json::to_string(&holder).unwrap();
    assert_eq!(text, r#"{"t":"1970-01-02T00:00:00Z"}"#);
    assert_eq!(serde_json::from_str::<Holder>(&text).unwrap(), holder);
    assert!(serde_json::from_str::<Holder>(r#"{"t":"yesterday"}"#).is_err());
}

fn base_scanner_metrics() -> ScannerMetrics {
    let mut scanner_metrics = ScannerMetrics {
        collected_at: at("2024-01-01T00:00:00Z"),
        current_cycle: 4,
        ongoing_buckets: 2,
        cycles_completed_at: vec![at("2024-01-01T00:00:00Z")],
        active_paths: vec!["b/2".into()],
        ..Default::default()
    };
    scanner_metrics.life_time_ops.insert("scan".into(), 1);
    scanner_metrics.last_minute.actions.insert("read".into(), ta(1, 10, 5, 5, 100));
    scanner_metrics
}

fn other_scanner_metrics() -> ScannerMetrics {
    let mut other_scanner_metrics = ScannerMetrics {
        collected_at: at("2024-02-01T00:00:00Z"),
        current_cycle: 5,
        ongoing_buckets: 7,
        current_started: at("2024-02-01T00:00:00Z"),
        cycles_completed_at: vec![at("2024-01-15T00:00:00Z"), at("2024-02-01T00:00:00Z")],
        active_paths: vec!["b/1".into()],
        ..Default::default()
    };
    other_scanner_metrics.life_time_ops.insert("scan".into(), 2);
    other_scanner_metrics.life_time_ilm.insert("expire".into(), 3);
    other_scanner_metrics.last_minute.actions.insert("read".into(), ta(2, 30, 3, 20, 50));
    other_scanner_metrics.last_minute.ilm.insert("transition".into(), ta(1, 1, 1, 1, 0));
    other_scanner_metrics
}

fn assert_scanner_metrics_merged(scanner_metrics: &ScannerMetrics) {
    assert_eq!((scanner_metrics.current_cycle, scanner_metrics.ongoing_buckets), (5, 7));
    assert_eq!(scanner_metrics.collected_at, at("2024-02-01T00:00:00Z"));
    assert_eq!(scanner_metrics.current_started, at("2024-02-01T00:00:00Z"));
    assert_eq!(scanner_metrics.cycles_completed_at.len(), 2);
    assert!(serde_json::to_string(scanner_metrics).unwrap().contains("cycle_complete_times\":[\"2024-01-15T00:00:00Z\""));
    assert_eq!((scanner_metrics.life_time_ops["scan"], scanner_metrics.life_time_ilm["expire"]), (3, 3));
    assert_eq!(scanner_metrics.last_minute.actions["read"], ta(3, 40, 3, 20, 150));
    assert_eq!(scanner_metrics.last_minute.ilm["transition"].count, 1);
    assert_eq!(scanner_metrics.active_paths, vec!["b/1", "b/2"]);
}

#[test]
fn scanner_metrics_merge_keeps_the_newest_cycle() {
    let mut scanner_metrics = base_scanner_metrics();
    let other_scanner_metrics = other_scanner_metrics();
    scanner_metrics.merge(&other_scanner_metrics);
    assert_scanner_metrics_merged(&scanner_metrics);
    // same cycle: the longer completion history wins, older data does not move the clock back
    let mut third_scanner_metrics = ScannerMetrics { current_cycle: 5, collected_at: at("2024-03-01T00:00:00Z"), ..Default::default() };
    third_scanner_metrics.merge(&other_scanner_metrics);
    assert_eq!(third_scanner_metrics.cycles_completed_at.len(), 2);
    assert_eq!(third_scanner_metrics.collected_at, at("2024-03-01T00:00:00Z"));
    // an older cycle changes nothing about the history
    let mut data = other_scanner_metrics.clone();
    data.merge(&ScannerMetrics { current_cycle: 1, cycles_completed_at: vec![at("2023-01-01T00:00:00Z")], ..Default::default() });
    assert_eq!(data.cycles_completed_at.len(), 2);
}

fn disk_metric(at_: &str, n: i32, ops: u64, io: u64) -> DiskMetric {
    let mut test_disk_metric = DiskMetric { collected_at: at(at_), n_disks: n, offline: 1, healing: 1, ..Default::default() };
    test_disk_metric.life_time_ops.insert("read".into(), ops);
    test_disk_metric.last_minute.operations.insert("read".into(), ta(1, 5, 5, 5, 1));
    test_disk_metric.io_stats = DiskIOStats { read_i_os: io, write_i_os: io, read_merges: 1, read_sectors: 1, read_ticks: 1, write_merges: 1, write_sectors: 1, write_ticks: 1, current_i_os: 1, total_ticks: 1, req_ticks: 1, discard_i_os: 1, discard_merges: 1, discard_sectors: 1, discard_ticks: 1, flush_i_os: 1, flush_ticks: 1 };
    test_disk_metric
}

#[test]
fn disk_metrics_merge_sums_counters_and_keeps_the_latest_time() {
    let mut test_disk_metric = disk_metric("2024-01-01T00:00:00Z", 2, 5, 10);
    test_disk_metric.merge(&disk_metric("2024-01-02T00:00:00Z", 3, 7, 20));
    assert_eq!((test_disk_metric.n_disks, test_disk_metric.offline, test_disk_metric.healing), (5, 2, 2));
    assert_eq!(test_disk_metric.life_time_ops["read"], 12);
    assert_eq!(test_disk_metric.last_minute.operations["read"].count, 2);
    assert_eq!((test_disk_metric.io_stats.read_i_os, test_disk_metric.io_stats.write_i_os, test_disk_metric.io_stats.flush_ticks, test_disk_metric.io_stats.discard_sectors), (30, 30, 2, 2));
    assert_eq!(test_disk_metric.collected_at, at("2024-01-02T00:00:00Z"));
    test_disk_metric.merge(&disk_metric("2023-01-01T00:00:00Z", 1, 0, 0));
    assert_eq!(test_disk_metric.collected_at, at("2024-01-02T00:00:00Z"));
}

#[test]
fn os_metrics_merge_creates_missing_maps() {
    let mut os_metrics = OSMetrics::default();
    let mut other_os_metrics = OSMetrics { collected_at: at("2024-01-01T00:00:00Z"), ..Default::default() };
    other_os_metrics.life_time_ops = Some(HashMap::from([("open".to_string(), 2u64)]));
    other_os_metrics.last_minute.operations = Some(HashMap::from([("open".to_string(), ta(1, 1, 1, 1, 0))]));
    os_metrics.merge(&other_os_metrics);
    os_metrics.merge(&other_os_metrics);
    assert_eq!(os_metrics.life_time_ops.as_ref().unwrap()["open"], 4);
    assert_eq!(os_metrics.last_minute.operations.as_ref().unwrap()["open"].count, 2);
    assert_eq!(os_metrics.collected_at, at("2024-01-01T00:00:00Z"));
    os_metrics.merge(&OSMetrics::default());
    assert_eq!(os_metrics.life_time_ops.as_ref().unwrap()["open"], 4);
    // the maps are written sorted, and an unset or empty map is left out
    let wire = serde_json::to_string(&os_metrics).unwrap();
    assert!(wire.contains(r#""life_time_ops":{"open":4}"#), "{}", wire);
    assert!(!serde_json::to_string(&OSMetrics::default()).unwrap().contains("life_time_ops"));
}

#[test]
fn batch_job_metrics_keep_the_newest_job_state() {
    let job = |id: &str, upd: &str, retries: i32| JobMetric { job_id: id.into(), last_update: at(upd), retry_attempts: retries, ..Default::default() };
    let mut batch_job_metrics = BatchJobMetrics { collected_at: at("2024-01-01T00:00:00Z"), ..Default::default() };
    batch_job_metrics.jobs.insert("j1".into(), job("j1", "2024-01-02T00:00:00Z", 1));
    let mut other_batch_job_metrics = BatchJobMetrics { collected_at: at("2024-01-05T00:00:00Z"), ..Default::default() };
    other_batch_job_metrics.jobs.insert("j1".into(), job("j1", "2024-01-01T00:00:00Z", 9)); // older: ignored
    other_batch_job_metrics.jobs.insert("j2".into(), job("j2", "2024-01-03T00:00:00Z", 2));
    batch_job_metrics.merge(&other_batch_job_metrics);
    assert_eq!(batch_job_metrics.jobs["j1"].retry_attempts, 1);
    assert_eq!(batch_job_metrics.jobs["j2"].retry_attempts, 2);
    assert_eq!(batch_job_metrics.collected_at, at("2024-01-05T00:00:00Z"));
    let mut third_batch_job_metrics = BatchJobMetrics::default();
    third_batch_job_metrics.jobs.insert("j1".into(), job("j1", "2024-02-01T00:00:00Z", 5));
    batch_job_metrics.merge(&third_batch_job_metrics);
    assert_eq!(batch_job_metrics.jobs["j1"].retry_attempts, 5);
    let null_jobs: BatchJobMetrics = serde_json::from_str(r#"{"Jobs":null}"#).unwrap();
    assert!(null_jobs.jobs.is_empty());
}

#[test]
fn site_resync_metrics_follow_the_newest_report() {
    let mut site_resync_metrics = SiteResyncMetrics { collected_at: at("2024-01-01T00:00:00Z"), resync_id: "old".into(), ..Default::default() };
    site_resync_metrics.merge(&SiteResyncMetrics { collected_at: at("2023-01-01T00:00:00Z"), resync_id: "older".into(), ..Default::default() });
    assert_eq!(site_resync_metrics.resync_id, "old");
    site_resync_metrics.merge(&SiteResyncMetrics { collected_at: at("2024-06-01T00:00:00Z"), resync_id: "new".into(), ..Default::default() });
    assert_eq!(site_resync_metrics.resync_id, "new");
}

fn assert_net_metrics_merge() {
    let line = |receiver: u64| NetDevLine { name: "eth0".into(), rx_bytes: receiver, ..Default::default() };
    let mut n = NetMetrics { collected_at: at("2024-01-01T00:00:00Z"), interface_name: "eth0".into(), net_stats: line(1) };
    n.merge(&NetMetrics { collected_at: at("2024-01-02T00:00:00Z"), interface_name: "eth1".into(), net_stats: line(2) });
    assert_eq!((n.net_stats.rx_bytes, n.collected_at), (3, at("2024-01-02T00:00:00Z")));
}

fn assert_mem_metrics_merge() {
    let mem = |token: u64, at_: &str| MemMetrics { collected_at: at(at_), info: MemInfo { total: token, used: token, free: token, available: token, shared: token, cache: token, buffers: token, ..Default::default() } };
    let mut test_mem = mem(10, "2024-01-01T00:00:00Z");
    test_mem.merge(&mem(5, "2024-01-03T00:00:00Z"));
    test_mem.merge(&mem(1, "2023-01-03T00:00:00Z"));
    assert_eq!((test_mem.info.total, test_mem.info.used, test_mem.info.free, test_mem.info.available, test_mem.info.shared, test_mem.info.cache, test_mem.info.buffers), (16, 16, 16, 16, 16, 16, 16));
    assert_eq!(test_mem.collected_at, at("2024-01-03T00:00:00Z"));
}

fn cpu_metrics(number: f64, load: f64, count: i32, with: bool) -> CPUMetrics {
    let times = |number: f64| TimesStat { user: number, system: number, idle: number, nice: number, iowait: number, irq: number, softirq: number, steal: number, guest: number, guest_nice: number, ..Default::default() };
    CPUMetrics {
        collected_at: at("2024-01-01T00:00:00Z"),
        times_stat: with.then(|| times(number)),
        load_stat: with.then_some(AvgStat { load1: load, load5: load, load15: load }),
        cpu_count: count,
    }
}

fn assert_cpu_metrics_merge() {
    let cpu = cpu_metrics;
    let mut test_cpu = cpu(0.0, 0.0, 0, false);
    test_cpu.merge(&cpu(1.5, 0.5, 4, true));
    assert_eq!((test_cpu.times_stat.as_ref().unwrap().user, test_cpu.load_stat.as_ref().unwrap().load5, test_cpu.cpu_count), (1.5, 0.5, 4));
    test_cpu.merge(&cpu(2.0, 1.0, 4, true));
    let token = test_cpu.times_stat.as_ref().unwrap();
    assert_eq!((token.user, token.system, token.idle, token.nice, token.iowait, token.irq, token.softirq, token.steal, token.guest, token.guest_nice), (3.5, 3.5, 3.5, 3.5, 3.5, 3.5, 3.5, 3.5, 3.5, 3.5));
    let load_stat = test_cpu.load_stat.as_ref().unwrap();
    assert_eq!((load_stat.load1, load_stat.load5, load_stat.load15, test_cpu.cpu_count), (1.5, 1.5, 1.5, 8));
    test_cpu.merge(&cpu(0.0, 0.0, 1, false));
    assert_eq!(test_cpu.cpu_count, 9);
    let mut later = cpu(0.0, 0.0, 0, false);
    later.collected_at = at("2024-05-05T00:00:00Z");
    test_cpu.merge(&later);
    assert_eq!(test_cpu.collected_at, at("2024-05-05T00:00:00Z"));
    assert_eq!(test_cpu.times_stat.as_ref().unwrap().user, 3.5);
}

#[test]
fn net_mem_and_cpu_metrics_merge() {
    assert_net_metrics_merge();
    assert_mem_metrics_merge();
    assert_cpu_metrics_merge();
}

fn rpc(at_: SystemTime, connected: i32, ping_at: SystemTime, ping: f64, max: f64) -> RPCMetrics {
    RPCMetrics {
        collected_at: at_,
        last_connect_time: at_,
        last_pong_time: ping_at,
        connected: connected,
        disconnected: 1,
        reconnect_count: 2,
        outgoing_streams: 3,
        incoming_streams: 4,
        outgoing_bytes: 5,
        incoming_bytes: 6,
        outgoing_messages: 7,
        incoming_messages: 8,
        out_queue: 9,
        last_ping_ms: ping,
        max_ping_dur_ms: max,
        ..Default::default()
    }
}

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

