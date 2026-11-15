//! Realtime metrics: bit masks, merge rules of every metric family, ordered maps and Go time encodings.
use s3lite_gostd::domain::kernel::gotime::Time;
use s3lite_gostd::vendor::gopsutil::{cpu::TimesStat, load::AvgStat};
use s3lite_madmin::*;
use std::collections::HashMap;
use std::time::{Duration, SystemTime};

fn at(s: &str) -> Time {
    serde_json::from_str(&format!("\"{}\"", s)).unwrap()
}

fn ta(count: u64, acc: u64, min: u64, max: u64, bytes: u64) -> TimedAction {
    TimedAction { Count: count, AccTime: acc, MinTime: min, MaxTime: max, Bytes: bytes }
}

#[test]
fn metric_types_are_a_bit_mask() {
    let mut t = MetricsScanner | MetricsDisk;
    t |= MetricsRuntime;
    assert!(t.Contains(MetricsDisk) && t.Contains(MetricsScanner | MetricsRuntime) && !t.Contains(MetricsOS));
    assert_eq!(t & MetricsDisk, MetricsDisk);
    assert_eq!(MetricType::from(3), MetricsScanner | MetricsDisk);
    assert!(MetricsAll.Contains(MetricsRuntime) && MetricsAll.Contains(MetricsNone));
    assert_eq!(serde_json::to_string(&MetricsAll).unwrap(), "1023");
}

#[test]
fn system_time_uses_the_go_time_encoding() {
    #[derive(serde::Serialize, serde::Deserialize, Debug, PartialEq)]
    struct Holder {
        #[serde(with = "s3lite_madmin::go_systime")]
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
        CollectedAt: at("2024-01-01T00:00:00Z"),
        CurrentCycle: 4,
        OngoingBuckets: 2,
        CyclesCompletedAt: vec![at("2024-01-01T00:00:00Z")],
        ActivePaths: vec!["b/2".into()],
        ..Default::default()
    };
    a.LifeTimeOps.insert("scan".into(), 1);
    a.LastMinute.Actions.insert("read".into(), ta(1, 10, 5, 5, 100));
    let mut b = ScannerMetrics {
        CollectedAt: at("2024-02-01T00:00:00Z"),
        CurrentCycle: 5,
        OngoingBuckets: 7,
        CurrentStarted: at("2024-02-01T00:00:00Z"),
        CyclesCompletedAt: vec![at("2024-01-15T00:00:00Z"), at("2024-02-01T00:00:00Z")],
        ActivePaths: vec!["b/1".into()],
        ..Default::default()
    };
    b.LifeTimeOps.insert("scan".into(), 2);
    b.LifeTimeILM.insert("expire".into(), 3);
    b.LastMinute.Actions.insert("read".into(), ta(2, 30, 3, 20, 50));
    b.LastMinute.ILM.insert("transition".into(), ta(1, 1, 1, 1, 0));
    a.Merge(&b);
    assert_eq!((a.CurrentCycle, a.OngoingBuckets), (5, 7));
    assert_eq!(a.CollectedAt, at("2024-02-01T00:00:00Z"));
    assert_eq!(a.CurrentStarted, at("2024-02-01T00:00:00Z"));
    assert_eq!(a.CyclesCompletedAt.len(), 2);
    assert!(serde_json::to_string(&a).unwrap().contains("cycle_complete_times\":[\"2024-01-15T00:00:00Z\""));
    assert_eq!((a.LifeTimeOps["scan"], a.LifeTimeILM["expire"]), (3, 3));
    assert_eq!(a.LastMinute.Actions["read"], ta(3, 40, 3, 20, 150));
    assert_eq!(a.LastMinute.ILM["transition"].Count, 1);
    assert_eq!(a.ActivePaths, vec!["b/1", "b/2"]);
    // same cycle: the longer completion history wins, older data does not move the clock back
    let mut c = ScannerMetrics { CurrentCycle: 5, CollectedAt: at("2024-03-01T00:00:00Z"), ..Default::default() };
    c.Merge(&b);
    assert_eq!(c.CyclesCompletedAt.len(), 2);
    assert_eq!(c.CollectedAt, at("2024-03-01T00:00:00Z"));
    // an older cycle changes nothing about the history
    let mut d = b.clone();
    d.Merge(&ScannerMetrics { CurrentCycle: 1, CyclesCompletedAt: vec![at("2023-01-01T00:00:00Z")], ..Default::default() });
    assert_eq!(d.CyclesCompletedAt.len(), 2);
}

#[test]
fn timed_actions_average_over_their_count() {
    assert_eq!(ta(0, 100, 0, 0, 100).Avg(), Duration::ZERO);
    assert_eq!(ta(0, 100, 0, 0, 100).AvgBytes(), 0);
    assert_eq!(ta(4, 100, 0, 0, 100).Avg(), Duration::from_nanos(25));
    assert_eq!(ta(4, 100, 0, 0, 100).AvgBytes(), 25);
}

fn disk_metric(at_: &str, n: i32, ops: u64, io: u64) -> DiskMetric {
    let mut d = DiskMetric { CollectedAt: at(at_), NDisks: n, Offline: 1, Healing: 1, ..Default::default() };
    d.LifeTimeOps.insert("read".into(), ops);
    d.LastMinute.Operations.insert("read".into(), ta(1, 5, 5, 5, 1));
    d.IOStats = DiskIOStats { ReadIOs: io, WriteIOs: io, ReadMerges: 1, ReadSectors: 1, ReadTicks: 1, WriteMerges: 1, WriteSectors: 1, WriteTicks: 1, CurrentIOs: 1, TotalTicks: 1, ReqTicks: 1, DiscardIOs: 1, DiscardMerges: 1, DiscardSectors: 1, DiscardTicks: 1, FlushIOs: 1, FlushTicks: 1 };
    d
}

#[test]
fn disk_metrics_merge_sums_counters_and_keeps_the_latest_time() {
    let mut a = disk_metric("2024-01-01T00:00:00Z", 2, 5, 10);
    a.Merge(&disk_metric("2024-01-02T00:00:00Z", 3, 7, 20));
    assert_eq!((a.NDisks, a.Offline, a.Healing), (5, 2, 2));
    assert_eq!(a.LifeTimeOps["read"], 12);
    assert_eq!(a.LastMinute.Operations["read"].Count, 2);
    assert_eq!((a.IOStats.ReadIOs, a.IOStats.WriteIOs, a.IOStats.FlushTicks, a.IOStats.DiscardSectors), (30, 30, 2, 2));
    assert_eq!(a.CollectedAt, at("2024-01-02T00:00:00Z"));
    a.Merge(&disk_metric("2023-01-01T00:00:00Z", 1, 0, 0));
    assert_eq!(a.CollectedAt, at("2024-01-02T00:00:00Z"));
}

#[test]
fn os_metrics_merge_creates_missing_maps() {
    let mut a = OSMetrics::default();
    let mut b = OSMetrics { CollectedAt: at("2024-01-01T00:00:00Z"), ..Default::default() };
    b.LifeTimeOps = Some(HashMap::from([("open".to_string(), 2u64)]));
    b.LastMinute.Operations = Some(HashMap::from([("open".to_string(), ta(1, 1, 1, 1, 0))]));
    a.Merge(&b);
    a.Merge(&b);
    assert_eq!(a.LifeTimeOps.as_ref().unwrap()["open"], 4);
    assert_eq!(a.LastMinute.Operations.as_ref().unwrap()["open"].Count, 2);
    assert_eq!(a.CollectedAt, at("2024-01-01T00:00:00Z"));
    a.Merge(&OSMetrics::default());
    assert_eq!(a.LifeTimeOps.as_ref().unwrap()["open"], 4);
    // the maps are written sorted, and an unset or empty map is left out
    let wire = serde_json::to_string(&a).unwrap();
    assert!(wire.contains(r#""life_time_ops":{"open":4}"#), "{}", wire);
    assert!(!serde_json::to_string(&OSMetrics::default()).unwrap().contains("life_time_ops"));
}

#[test]
fn batch_job_metrics_keep_the_newest_job_state() {
    let job = |id: &str, upd: &str, retries: i32| JobMetric { JobID: id.into(), LastUpdate: at(upd), RetryAttempts: retries, ..Default::default() };
    let mut a = BatchJobMetrics { CollectedAt: at("2024-01-01T00:00:00Z"), ..Default::default() };
    a.Jobs.insert("j1".into(), job("j1", "2024-01-02T00:00:00Z", 1));
    let mut b = BatchJobMetrics { CollectedAt: at("2024-01-05T00:00:00Z"), ..Default::default() };
    b.Jobs.insert("j1".into(), job("j1", "2024-01-01T00:00:00Z", 9)); // older: ignored
    b.Jobs.insert("j2".into(), job("j2", "2024-01-03T00:00:00Z", 2));
    a.Merge(&b);
    assert_eq!(a.Jobs["j1"].RetryAttempts, 1);
    assert_eq!(a.Jobs["j2"].RetryAttempts, 2);
    assert_eq!(a.CollectedAt, at("2024-01-05T00:00:00Z"));
    let mut c = BatchJobMetrics::default();
    c.Jobs.insert("j1".into(), job("j1", "2024-02-01T00:00:00Z", 5));
    a.Merge(&c);
    assert_eq!(a.Jobs["j1"].RetryAttempts, 5);
    let null_jobs: BatchJobMetrics = serde_json::from_str(r#"{"Jobs":null}"#).unwrap();
    assert!(null_jobs.Jobs.is_empty());
}

#[test]
fn site_resync_metrics_follow_the_newest_report() {
    let mut a = SiteResyncMetrics { CollectedAt: at("2024-01-01T00:00:00Z"), ResyncID: "old".into(), ..Default::default() };
    a.Merge(&SiteResyncMetrics { CollectedAt: at("2023-01-01T00:00:00Z"), ResyncID: "older".into(), ..Default::default() });
    assert_eq!(a.ResyncID, "old");
    a.Merge(&SiteResyncMetrics { CollectedAt: at("2024-06-01T00:00:00Z"), ResyncID: "new".into(), ..Default::default() });
    assert_eq!(a.ResyncID, "new");
}

#[test]
fn net_mem_and_cpu_metrics_merge() {
    let line = |rx: u64| NetDevLine { Name: "eth0".into(), RxBytes: rx, ..Default::default() };
    let mut n = NetMetrics { CollectedAt: at("2024-01-01T00:00:00Z"), InterfaceName: "eth0".into(), NetStats: line(1) };
    n.Merge(&NetMetrics { CollectedAt: at("2024-01-02T00:00:00Z"), InterfaceName: "eth1".into(), NetStats: line(2) });
    assert_eq!((n.NetStats.RxBytes, n.CollectedAt), (3, at("2024-01-02T00:00:00Z")));

    let mem = |t: u64, at_: &str| MemMetrics { CollectedAt: at(at_), Info: MemInfo { Total: t, Used: t, Free: t, Available: t, Shared: t, Cache: t, Buffers: t, ..Default::default() } };
    let mut m = mem(10, "2024-01-01T00:00:00Z");
    m.Merge(&mem(5, "2024-01-03T00:00:00Z"));
    m.Merge(&mem(1, "2023-01-03T00:00:00Z"));
    assert_eq!((m.Info.Total, m.Info.Used, m.Info.Free, m.Info.Available, m.Info.Shared, m.Info.Cache, m.Info.Buffers), (16, 16, 16, 16, 16, 16, 16));
    assert_eq!(m.CollectedAt, at("2024-01-03T00:00:00Z"));

    let times = |u: f64| TimesStat { User: u, System: u, Idle: u, Nice: u, Iowait: u, Irq: u, Softirq: u, Steal: u, Guest: u, GuestNice: u, ..Default::default() };
    let cpu = |u: f64, load: f64, count: i32, with: bool| CPUMetrics {
        CollectedAt: at("2024-01-01T00:00:00Z"),
        TimesStat: with.then(|| times(u)),
        LoadStat: with.then(|| AvgStat { Load1: load, Load5: load, Load15: load }),
        CPUCount: count,
    };
    let mut c = cpu(0.0, 0.0, 0, false);
    c.Merge(&cpu(1.5, 0.5, 4, true));
    assert_eq!((c.TimesStat.as_ref().unwrap().User, c.LoadStat.as_ref().unwrap().Load5, c.CPUCount), (1.5, 0.5, 4));
    c.Merge(&cpu(2.0, 1.0, 4, true));
    let t = c.TimesStat.as_ref().unwrap();
    assert_eq!((t.User, t.System, t.Idle, t.Nice, t.Iowait, t.Irq, t.Softirq, t.Steal, t.Guest, t.GuestNice), (3.5, 3.5, 3.5, 3.5, 3.5, 3.5, 3.5, 3.5, 3.5, 3.5));
    let l = c.LoadStat.as_ref().unwrap();
    assert_eq!((l.Load1, l.Load5, l.Load15, c.CPUCount), (1.5, 1.5, 1.5, 8));
    c.Merge(&cpu(0.0, 0.0, 1, false));
    assert_eq!(c.CPUCount, 9);
    let mut later = cpu(0.0, 0.0, 0, false);
    later.CollectedAt = at("2024-05-05T00:00:00Z");
    c.Merge(&later);
    assert_eq!(c.CollectedAt, at("2024-05-05T00:00:00Z"));
    assert_eq!(c.TimesStat.as_ref().unwrap().User, 3.5);
}

fn rpc(at_: SystemTime, connected: i32, ping_at: SystemTime, ping: f64, max: f64) -> RPCMetrics {
    RPCMetrics {
        CollectedAt: at_,
        LastConnectTime: at_,
        LastPongTime: ping_at,
        Connected: connected,
        Disconnected: 1,
        ReconnectCount: 2,
        OutgoingStreams: 3,
        IncomingStreams: 4,
        OutgoingBytes: 5,
        IncomingBytes: 6,
        OutgoingMessages: 7,
        IncomingMessages: 8,
        OutQueue: 9,
        LastPingMS: ping,
        MaxPingDurMS: max,
        ..Default::default()
    }
}

#[test]
fn rpc_metrics_merge_recursively_by_destination_and_caller() {
    let t1 = SystemTime::UNIX_EPOCH + Duration::from_secs(100);
    let t2 = SystemTime::UNIX_EPOCH + Duration::from_secs(200);
    let mut a = rpc(t1, 1, t1, 1.0, 5.0);
    a.ByDestination.insert("d".into(), rpc(t1, 1, t1, 1.0, 1.0));
    let mut b = rpc(t2, 2, t2, 2.0, 3.0);
    b.ByDestination.insert("d".into(), rpc(t2, 2, t2, 2.0, 2.0));
    b.ByCaller.insert("c".into(), rpc(t2, 5, t2, 9.0, 9.0));
    a.Merge(&b);
    assert_eq!((a.Connected, a.Disconnected, a.ReconnectCount, a.OutQueue), (3, 2, 4, 18));
    assert_eq!((a.OutgoingStreams, a.IncomingStreams, a.OutgoingBytes, a.IncomingBytes, a.OutgoingMessages, a.IncomingMessages), (6, 8, 10, 12, 14, 16));
    assert_eq!((a.CollectedAt, a.LastConnectTime, a.LastPongTime), (t2, t2, t2));
    assert_eq!((a.LastPingMS, a.MaxPingDurMS), (2.0, 5.0));
    assert_eq!((a.ByDestination["d"].Connected, a.ByDestination["d"].LastPingMS, a.ByCaller["c"].Connected), (3, 2.0, 5));
    // an older report moves no clock and no ping, a larger maximum wins
    a.Merge(&rpc(t1, 0, t1, 7.0, 8.0));
    assert_eq!((a.LastPongTime, a.LastPingMS, a.MaxPingDurMS), (t2, 2.0, 8.0));
    // the empty value is the Go zero time and survives the wire
    let zero = RPCMetrics::default();
    let text = serde_json::to_string(&zero).unwrap();
    assert!(text.contains("0001-01-01T00:00:00Z"), "{}", text);
    assert_eq!(serde_json::from_str::<RPCMetrics>(&text).unwrap().CollectedAt, zero.CollectedAt);
}

#[test]
fn runtime_metrics_merge_adds_values_and_histograms() {
    let hist = |counts: &[u64], buckets: &[f64]| Float64Histogram { Counts: counts.to_vec(), Buckets: buckets.to_vec() };
    let mut a = RuntimeMetrics { N: 1, ..Default::default() };
    a.UintMetrics.insert("gc".into(), 1);
    a.FloatMetrics.insert("pause".into(), 0.5);
    let mut b = RuntimeMetrics { N: 2, ..Default::default() };
    b.UintMetrics.insert("gc".into(), 4);
    b.UintMetrics.insert("heap".into(), 9);
    b.FloatMetrics.insert("pause".into(), 0.25);
    b.HistMetrics.insert("lat".into(), hist(&[1, 2], &[0.0, 1.0, 2.0]));
    a.Merge(&b);
    assert_eq!((a.UintMetrics["gc"], a.UintMetrics["heap"], a.FloatMetrics["pause"], a.N), (5, 9, 0.75, 3));
    assert_eq!(a.HistMetrics["lat"].Counts, vec![1, 2]); // first one is taken as is
    a.Merge(&b);
    assert_eq!(a.HistMetrics["lat"].Counts, vec![2, 4]);
    // histograms with different buckets are not added
    let mut c = RuntimeMetrics::default();
    c.HistMetrics.insert("lat".into(), hist(&[7], &[0.0, 9.0]));
    a.Merge(&c);
    assert_eq!(a.HistMetrics["lat"].Counts, vec![2, 4]);
    let wire = serde_json::to_string(&a).unwrap();
    assert!(wire.find("\"gc\"").unwrap() < wire.find("\"heap\"").unwrap(), "{}", wire);
}

#[test]
fn realtime_metrics_merge_everything() {
    let mut a = RealtimeMetrics { Hosts: vec!["h1".into()], Errors: vec!["e1".into()], ..Default::default() };
    a.Aggregated.Disk = Some(disk_metric("2024-01-01T00:00:00Z", 1, 1, 1));
    a.ByDisk.insert("sda".into(), disk_metric("2024-01-01T00:00:00Z", 1, 1, 1));
    let mut b = RealtimeMetrics { Hosts: vec!["h2".into()], Errors: vec!["e2".into()], Final: true, ..Default::default() };
    b.Aggregated.Disk = Some(disk_metric("2024-01-02T00:00:00Z", 2, 2, 2));
    b.Aggregated.Scanner = Some(ScannerMetrics { CurrentCycle: 3, ..Default::default() });
    b.Aggregated.OS = Some(OSMetrics::default());
    b.Aggregated.BatchJobs = Some(BatchJobMetrics::default());
    b.Aggregated.SiteResync = Some(SiteResyncMetrics::default());
    b.Aggregated.Net = Some(NetMetrics { NetStats: NetDevLine { RxBytes: 4, ..Default::default() }, ..Default::default() });
    b.Aggregated.Mem = Some(MemMetrics::default());
    b.Aggregated.CPU = Some(CPUMetrics { CPUCount: 2, ..Default::default() });
    b.Aggregated.RPC = Some(RPCMetrics { Connected: 6, ..Default::default() });
    b.Aggregated.Go = Some(RuntimeMetrics { N: 1, ..Default::default() });
    b.ByHost.insert("h2".into(), Metrics::default());
    b.ByDisk.insert("sda".into(), disk_metric("2024-01-02T00:00:00Z", 1, 5, 5));
    b.ByDisk.insert("sdb".into(), disk_metric("2024-01-02T00:00:00Z", 1, 5, 5));
    let before = a.clone().Aggregated.Disk.unwrap().NDisks;
    a.Merge(&RealtimeMetrics::default()); // sections the other side does not have are kept
    assert_eq!(a.Aggregated.Disk.as_ref().unwrap().NDisks, before);
    a.Merge(&b);
    assert_eq!((a.Hosts.len(), a.Errors.len(), a.Final), (2, 2, true));
    let agg = &a.Aggregated;
    assert_eq!(agg.Disk.as_ref().unwrap().NDisks, 3);
    assert_eq!(agg.Scanner.as_ref().unwrap().CurrentCycle, 3);
    assert_eq!((agg.Net.as_ref().unwrap().NetStats.RxBytes, agg.CPU.as_ref().unwrap().CPUCount, agg.RPC.as_ref().unwrap().Connected, agg.Go.as_ref().unwrap().N), (4, 2, 6, 1));
    assert!(agg.OS.is_some() && agg.BatchJobs.is_some() && agg.SiteResync.is_some() && agg.Mem.is_some());
    assert_eq!(a.ByDisk["sda"].NDisks, 2);
    assert_eq!(a.ByDisk["sdb"].NDisks, 1);
    assert!(a.ByHost.contains_key("h2"));
    // merging into existing sections combines them
    a.Merge(&b);
    assert_eq!(a.Aggregated.Disk.as_ref().unwrap().NDisks, 5);
    assert_eq!(a.Aggregated.RPC.as_ref().unwrap().Connected, 12);
}

#[test]
fn metrics_options_are_plain_values() {
    let o = MetricsOptions { Type: MetricsAll, N: 3, Interval: Duration::from_secs(1), ByHost: true, ..Default::default() };
    assert_eq!(o.clone(), o);
    assert_ne!(o, MetricsOptions::default());
    assert!(format!("{:?}", o).contains("ByHost"));
}
