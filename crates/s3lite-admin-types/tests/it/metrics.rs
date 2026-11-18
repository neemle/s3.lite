//! Realtime metrics: bit masks, merge rules of every metric family, ordered maps and Go time encodings.
use s3lite_time::Timestamp;
use s3lite_admin_types::{AvgStat, TimesStat};
use s3lite_admin_types::*;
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
    let mut t = METRICS_SCANNER | METRICS_DISK;
    t |= METRICS_RUNTIME;
    assert!(t.includes(METRICS_DISK) && t.includes(METRICS_SCANNER | METRICS_RUNTIME) && !t.includes(METRICS_OS));
    assert_eq!(t & METRICS_DISK, METRICS_DISK);
    assert_eq!(MetricType::from(3), METRICS_SCANNER | METRICS_DISK);
    assert!(METRICS_ALL.includes(METRICS_RUNTIME) && METRICS_ALL.includes(METRICS_NONE));
    assert_eq!(serde_json::to_string(&METRICS_ALL).unwrap(), "1023");
}

#[test]
fn system_time_uses_the_go_time_encoding() {
    #[derive(serde::Serialize, serde::Deserialize, Debug, PartialEq)]
    struct Holder {
        #[serde(with = "s3lite_admin_types::go_systime")]
        t: SystemTime,
    }
    let h = Holder { t: SystemTime::UNIX_EPOCH + Duration::from_secs(86_400) };
    let text = serde_json::to_string(&h).unwrap();
    assert_eq!(text, r#"{"t":"1970-01-02T00:00:00Z"}"#);
    assert_eq!(serde_json::from_str::<Holder>(&text).unwrap(), h);
    assert!(serde_json::from_str::<Holder>(r#"{"t":"yesterday"}"#).is_err());
}

#[test]
fn scanner_metrics_merge_keeps_the_newest_cycle() {
    let mut a = ScannerMetrics {
        collected_at: at("2024-01-01T00:00:00Z"),
        current_cycle: 4,
        ongoing_buckets: 2,
        cycles_completed_at: vec![at("2024-01-01T00:00:00Z")],
        active_paths: vec!["b/2".into()],
        ..Default::default()
    };
    a.life_time_ops.insert("scan".into(), 1);
    a.last_minute.actions.insert("read".into(), ta(1, 10, 5, 5, 100));
    let mut b = ScannerMetrics {
        collected_at: at("2024-02-01T00:00:00Z"),
        current_cycle: 5,
        ongoing_buckets: 7,
        current_started: at("2024-02-01T00:00:00Z"),
        cycles_completed_at: vec![at("2024-01-15T00:00:00Z"), at("2024-02-01T00:00:00Z")],
        active_paths: vec!["b/1".into()],
        ..Default::default()
    };
    b.life_time_ops.insert("scan".into(), 2);
    b.life_time_ilm.insert("expire".into(), 3);
    b.last_minute.actions.insert("read".into(), ta(2, 30, 3, 20, 50));
    b.last_minute.ilm.insert("transition".into(), ta(1, 1, 1, 1, 0));
    a.merge(&b);
    assert_eq!((a.current_cycle, a.ongoing_buckets), (5, 7));
    assert_eq!(a.collected_at, at("2024-02-01T00:00:00Z"));
    assert_eq!(a.current_started, at("2024-02-01T00:00:00Z"));
    assert_eq!(a.cycles_completed_at.len(), 2);
    assert!(serde_json::to_string(&a).unwrap().contains("cycle_complete_times\":[\"2024-01-15T00:00:00Z\""));
    assert_eq!((a.life_time_ops["scan"], a.life_time_ilm["expire"]), (3, 3));
    assert_eq!(a.last_minute.actions["read"], ta(3, 40, 3, 20, 150));
    assert_eq!(a.last_minute.ilm["transition"].count, 1);
    assert_eq!(a.active_paths, vec!["b/1", "b/2"]);
    // same cycle: the longer completion history wins, older data does not move the clock back
    let mut c = ScannerMetrics { current_cycle: 5, collected_at: at("2024-03-01T00:00:00Z"), ..Default::default() };
    c.merge(&b);
    assert_eq!(c.cycles_completed_at.len(), 2);
    assert_eq!(c.collected_at, at("2024-03-01T00:00:00Z"));
    // an older cycle changes nothing about the history
    let mut d = b.clone();
    d.merge(&ScannerMetrics { current_cycle: 1, cycles_completed_at: vec![at("2023-01-01T00:00:00Z")], ..Default::default() });
    assert_eq!(d.cycles_completed_at.len(), 2);
}

fn disk_metric(at_: &str, n: i32, ops: u64, io: u64) -> DiskMetric {
    let mut d = DiskMetric { collected_at: at(at_), n_disks: n, offline: 1, healing: 1, ..Default::default() };
    d.life_time_ops.insert("read".into(), ops);
    d.last_minute.operations.insert("read".into(), ta(1, 5, 5, 5, 1));
    d.io_stats = DiskIOStats { read_i_os: io, write_i_os: io, read_merges: 1, read_sectors: 1, read_ticks: 1, write_merges: 1, write_sectors: 1, write_ticks: 1, current_i_os: 1, total_ticks: 1, req_ticks: 1, discard_i_os: 1, discard_merges: 1, discard_sectors: 1, discard_ticks: 1, flush_i_os: 1, flush_ticks: 1 };
    d
}

#[test]
fn disk_metrics_merge_sums_counters_and_keeps_the_latest_time() {
    let mut a = disk_metric("2024-01-01T00:00:00Z", 2, 5, 10);
    a.merge(&disk_metric("2024-01-02T00:00:00Z", 3, 7, 20));
    assert_eq!((a.n_disks, a.offline, a.healing), (5, 2, 2));
    assert_eq!(a.life_time_ops["read"], 12);
    assert_eq!(a.last_minute.operations["read"].count, 2);
    assert_eq!((a.io_stats.read_i_os, a.io_stats.write_i_os, a.io_stats.flush_ticks, a.io_stats.discard_sectors), (30, 30, 2, 2));
    assert_eq!(a.collected_at, at("2024-01-02T00:00:00Z"));
    a.merge(&disk_metric("2023-01-01T00:00:00Z", 1, 0, 0));
    assert_eq!(a.collected_at, at("2024-01-02T00:00:00Z"));
}

#[test]
fn os_metrics_merge_creates_missing_maps() {
    let mut a = OSMetrics::default();
    let mut b = OSMetrics { collected_at: at("2024-01-01T00:00:00Z"), ..Default::default() };
    b.life_time_ops = Some(HashMap::from([("open".to_string(), 2u64)]));
    b.last_minute.operations = Some(HashMap::from([("open".to_string(), ta(1, 1, 1, 1, 0))]));
    a.merge(&b);
    a.merge(&b);
    assert_eq!(a.life_time_ops.as_ref().unwrap()["open"], 4);
    assert_eq!(a.last_minute.operations.as_ref().unwrap()["open"].count, 2);
    assert_eq!(a.collected_at, at("2024-01-01T00:00:00Z"));
    a.merge(&OSMetrics::default());
    assert_eq!(a.life_time_ops.as_ref().unwrap()["open"], 4);
    // the maps are written sorted, and an unset or empty map is left out
    let wire = serde_json::to_string(&a).unwrap();
    assert!(wire.contains(r#""life_time_ops":{"open":4}"#), "{}", wire);
    assert!(!serde_json::to_string(&OSMetrics::default()).unwrap().contains("life_time_ops"));
}

#[test]
fn batch_job_metrics_keep_the_newest_job_state() {
    let job = |id: &str, upd: &str, retries: i32| JobMetric { job_id: id.into(), last_update: at(upd), retry_attempts: retries, ..Default::default() };
    let mut a = BatchJobMetrics { collected_at: at("2024-01-01T00:00:00Z"), ..Default::default() };
    a.jobs.insert("j1".into(), job("j1", "2024-01-02T00:00:00Z", 1));
    let mut b = BatchJobMetrics { collected_at: at("2024-01-05T00:00:00Z"), ..Default::default() };
    b.jobs.insert("j1".into(), job("j1", "2024-01-01T00:00:00Z", 9)); // older: ignored
    b.jobs.insert("j2".into(), job("j2", "2024-01-03T00:00:00Z", 2));
    a.merge(&b);
    assert_eq!(a.jobs["j1"].retry_attempts, 1);
    assert_eq!(a.jobs["j2"].retry_attempts, 2);
    assert_eq!(a.collected_at, at("2024-01-05T00:00:00Z"));
    let mut c = BatchJobMetrics::default();
    c.jobs.insert("j1".into(), job("j1", "2024-02-01T00:00:00Z", 5));
    a.merge(&c);
    assert_eq!(a.jobs["j1"].retry_attempts, 5);
    let null_jobs: BatchJobMetrics = serde_json::from_str(r#"{"Jobs":null}"#).unwrap();
    assert!(null_jobs.jobs.is_empty());
}

#[test]
fn site_resync_metrics_follow_the_newest_report() {
    let mut a = SiteResyncMetrics { collected_at: at("2024-01-01T00:00:00Z"), resync_id: "old".into(), ..Default::default() };
    a.merge(&SiteResyncMetrics { collected_at: at("2023-01-01T00:00:00Z"), resync_id: "older".into(), ..Default::default() });
    assert_eq!(a.resync_id, "old");
    a.merge(&SiteResyncMetrics { collected_at: at("2024-06-01T00:00:00Z"), resync_id: "new".into(), ..Default::default() });
    assert_eq!(a.resync_id, "new");
}

#[test]
fn net_mem_and_cpu_metrics_merge() {
    let line = |receiver: u64| NetDevLine { name: "eth0".into(), rx_bytes: receiver, ..Default::default() };
    let mut n = NetMetrics { collected_at: at("2024-01-01T00:00:00Z"), interface_name: "eth0".into(), net_stats: line(1) };
    n.merge(&NetMetrics { collected_at: at("2024-01-02T00:00:00Z"), interface_name: "eth1".into(), net_stats: line(2) });
    assert_eq!((n.net_stats.rx_bytes, n.collected_at), (3, at("2024-01-02T00:00:00Z")));

    let mem = |t: u64, at_: &str| MemMetrics { collected_at: at(at_), info: MemInfo { total: t, used: t, free: t, available: t, shared: t, cache: t, buffers: t, ..Default::default() } };
    let mut m = mem(10, "2024-01-01T00:00:00Z");
    m.merge(&mem(5, "2024-01-03T00:00:00Z"));
    m.merge(&mem(1, "2023-01-03T00:00:00Z"));
    assert_eq!((m.info.total, m.info.used, m.info.free, m.info.available, m.info.shared, m.info.cache, m.info.buffers), (16, 16, 16, 16, 16, 16, 16));
    assert_eq!(m.collected_at, at("2024-01-03T00:00:00Z"));

    let times = |u: f64| TimesStat { user: u, system: u, idle: u, nice: u, iowait: u, irq: u, softirq: u, steal: u, guest: u, guest_nice: u, ..Default::default() };
    let cpu = |u: f64, load: f64, count: i32, with: bool| CPUMetrics {
        collected_at: at("2024-01-01T00:00:00Z"),
        times_stat: with.then(|| times(u)),
        load_stat: with.then_some(AvgStat { load1: load, load5: load, load15: load }),
        cpu_count: count,
    };
    let mut c = cpu(0.0, 0.0, 0, false);
    c.merge(&cpu(1.5, 0.5, 4, true));
    assert_eq!((c.times_stat.as_ref().unwrap().user, c.load_stat.as_ref().unwrap().load5, c.cpu_count), (1.5, 0.5, 4));
    c.merge(&cpu(2.0, 1.0, 4, true));
    let t = c.times_stat.as_ref().unwrap();
    assert_eq!((t.user, t.system, t.idle, t.nice, t.iowait, t.irq, t.softirq, t.steal, t.guest, t.guest_nice), (3.5, 3.5, 3.5, 3.5, 3.5, 3.5, 3.5, 3.5, 3.5, 3.5));
    let l = c.load_stat.as_ref().unwrap();
    assert_eq!((l.load1, l.load5, l.load15, c.cpu_count), (1.5, 1.5, 1.5, 8));
    c.merge(&cpu(0.0, 0.0, 1, false));
    assert_eq!(c.cpu_count, 9);
    let mut later = cpu(0.0, 0.0, 0, false);
    later.collected_at = at("2024-05-05T00:00:00Z");
    c.merge(&later);
    assert_eq!(c.collected_at, at("2024-05-05T00:00:00Z"));
    assert_eq!(c.times_stat.as_ref().unwrap().user, 3.5);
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
    let mut a = rpc(t1, 1, t1, 1.0, 5.0);
    a.by_destination.insert("d".into(), rpc(t1, 1, t1, 1.0, 1.0));
    let mut b = rpc(t2, 2, t2, 2.0, 3.0);
    b.by_destination.insert("d".into(), rpc(t2, 2, t2, 2.0, 2.0));
    b.by_caller.insert("c".into(), rpc(t2, 5, t2, 9.0, 9.0));
    a.merge(&b);
    assert_eq!((a.connected, a.disconnected, a.reconnect_count, a.out_queue), (3, 2, 4, 18));
    assert_eq!((a.outgoing_streams, a.incoming_streams, a.outgoing_bytes, a.incoming_bytes, a.outgoing_messages, a.incoming_messages), (6, 8, 10, 12, 14, 16));
    assert_eq!((a.collected_at, a.last_connect_time, a.last_pong_time), (t2, t2, t2));
    assert_eq!((a.last_ping_ms, a.max_ping_dur_ms), (2.0, 5.0));
    assert_eq!((a.by_destination["d"].connected, a.by_destination["d"].last_ping_ms, a.by_caller["c"].connected), (3, 2.0, 5));
    // an older report moves no clock and no ping, a larger maximum wins
    a.merge(&rpc(t1, 0, t1, 7.0, 8.0));
    assert_eq!((a.last_pong_time, a.last_ping_ms, a.max_ping_dur_ms), (t2, 2.0, 8.0));
    // the empty value is the Go zero time and survives the wire
    let zero = RPCMetrics::default();
    let text = serde_json::to_string(&zero).unwrap();
    assert!(text.contains("0001-01-01T00:00:00Z"), "{}", text);
    assert_eq!(serde_json::from_str::<RPCMetrics>(&text).unwrap().collected_at, zero.collected_at);
}

#[test]
fn runtime_metrics_merge_adds_values_and_histograms() {
    let hist = |counts: &[u64], buckets: &[f64]| Float64Histogram { counts: counts.to_vec(), buckets: buckets.to_vec() };
    let mut a = RuntimeMetrics { n: 1, ..Default::default() };
    a.uint_metrics.insert("gc".into(), 1);
    a.float_metrics.insert("pause".into(), 0.5);
    let mut b = RuntimeMetrics { n: 2, ..Default::default() };
    b.uint_metrics.insert("gc".into(), 4);
    b.uint_metrics.insert("heap".into(), 9);
    b.float_metrics.insert("pause".into(), 0.25);
    b.hist_metrics.insert("lat".into(), hist(&[1, 2], &[0.0, 1.0, 2.0]));
    a.merge(&b);
    assert_eq!((a.uint_metrics["gc"], a.uint_metrics["heap"], a.float_metrics["pause"], a.n), (5, 9, 0.75, 3));
    assert_eq!(a.hist_metrics["lat"].counts, vec![1, 2]); // first one is taken as is
    a.merge(&b);
    assert_eq!(a.hist_metrics["lat"].counts, vec![2, 4]);
    // histograms with different buckets are not added
    let mut c = RuntimeMetrics::default();
    c.hist_metrics.insert("lat".into(), hist(&[7], &[0.0, 9.0]));
    a.merge(&c);
    assert_eq!(a.hist_metrics["lat"].counts, vec![2, 4]);
    let wire = serde_json::to_string(&a).unwrap();
    assert!(wire.find("\"gc\"").unwrap() < wire.find("\"heap\"").unwrap(), "{}", wire);
}

#[test]
fn realtime_metrics_merge_everything() {
    let mut a = RealtimeMetrics { hosts: vec!["h1".into()], errors: vec!["e1".into()], ..Default::default() };
    a.aggregated.disk = Some(disk_metric("2024-01-01T00:00:00Z", 1, 1, 1));
    a.by_disk.insert("sda".into(), disk_metric("2024-01-01T00:00:00Z", 1, 1, 1));
    let mut b = RealtimeMetrics { hosts: vec!["h2".into()], errors: vec!["e2".into()], final_: true, ..Default::default() };
    b.aggregated.disk = Some(disk_metric("2024-01-02T00:00:00Z", 2, 2, 2));
    b.aggregated.scanner = Some(ScannerMetrics { current_cycle: 3, ..Default::default() });
    b.aggregated.os = Some(OSMetrics::default());
    b.aggregated.batch_jobs = Some(BatchJobMetrics::default());
    b.aggregated.site_resync = Some(SiteResyncMetrics::default());
    b.aggregated.net = Some(NetMetrics { net_stats: NetDevLine { rx_bytes: 4, ..Default::default() }, ..Default::default() });
    b.aggregated.mem = Some(MemMetrics::default());
    b.aggregated.cpu = Some(CPUMetrics { cpu_count: 2, ..Default::default() });
    b.aggregated.rpc = Some(RPCMetrics { connected: 6, ..Default::default() });
    b.aggregated.go = Some(RuntimeMetrics { n: 1, ..Default::default() });
    b.by_host.insert("h2".into(), Metrics::default());
    b.by_disk.insert("sda".into(), disk_metric("2024-01-02T00:00:00Z", 1, 5, 5));
    b.by_disk.insert("sdb".into(), disk_metric("2024-01-02T00:00:00Z", 1, 5, 5));
    let before = a.clone().aggregated.disk.unwrap().n_disks;
    a.merge(&RealtimeMetrics::default()); // sections the other side does not have are kept
    assert_eq!(a.aggregated.disk.as_ref().unwrap().n_disks, before);
    a.merge(&b);
    assert_eq!((a.hosts.len(), a.errors.len(), a.final_), (2, 2, true));
    let agg = &a.aggregated;
    assert_eq!(agg.disk.as_ref().unwrap().n_disks, 3);
    assert_eq!(agg.scanner.as_ref().unwrap().current_cycle, 3);
    assert_eq!((agg.net.as_ref().unwrap().net_stats.rx_bytes, agg.cpu.as_ref().unwrap().cpu_count, agg.rpc.as_ref().unwrap().connected, agg.go.as_ref().unwrap().n), (4, 2, 6, 1));
    assert!(agg.os.is_some() && agg.batch_jobs.is_some() && agg.site_resync.is_some() && agg.mem.is_some());
    assert_eq!(a.by_disk["sda"].n_disks, 2);
    assert_eq!(a.by_disk["sdb"].n_disks, 1);
    assert!(a.by_host.contains_key("h2"));
    // merging into existing sections combines them
    a.merge(&b);
    assert_eq!(a.aggregated.disk.as_ref().unwrap().n_disks, 5);
    assert_eq!(a.aggregated.rpc.as_ref().unwrap().connected, 12);
}

#[test]
fn metrics_options_are_plain_values() {
    let o = MetricsOptions { type_: METRICS_ALL, n: 3, interval: Duration::from_secs(1), by_host: true, ..Default::default() };
    assert_eq!(o.clone(), o);
    assert_ne!(o, MetricsOptions::default());
    assert!(format!("{o:?}").contains("by_host"));
}
