use super::*;
use s3lite_time::Timestamp;
use serde_json::json;
use std::time::Duration;

#[test]
fn storage_info_combines_peer_disk_counts_and_decodes_legacy_nil_fields() {
    let peer: BackendInfo = serde_json::from_value(json!({
        "Type": ERASURE,
        "OnlineDisks": {"node-1": 3, "node-2": 2},
        "OfflineDisks": null,
        "StandardSCData": [2], "StandardSCParities": [2],
        "TotalSets": [2], "DrivesPerSet": [4], "RRSCData": null
    }))
    .unwrap();
    let mut local = BackendDisks::default();
    local.insert("node-1".into(), 1);
    local.insert("node-3".into(), 4);
    let combined = local.merge(&peer.online_disks);
    assert_eq!(combined["node-1"], 4);
    assert_eq!(combined["node-2"], 2);
    assert_eq!(combined["node-3"], 4);
    assert_eq!(combined.sum(), 10);
    assert_eq!(local["node-1"], 1);
    assert!(peer.offline_disks.is_empty());
    assert!(peer.rrsc_data.is_empty());
    assert!(serde_json::from_value::<BackendInfo>(json!({"OnlineDisks": []})).is_err());
    assert!(serde_json::from_value::<BackendInfo>(json!({"TotalSets": "two"})).is_err());
    let rendered = serde_json::to_value(peer).unwrap();
    assert_eq!(rendered["OnlineDisks"], json!({"node-1": 3, "node-2": 2}));
    assert_eq!(rendered["DrivesPerSet"], json!([4]));
    assert!(rendered["RRSCData"].is_null() && rendered["OfflineDisks"].is_null());
}

macro_rules! assert_wire_names {
    ($name:ty, $names:expr) => {
        for text in $names {
            let state: $name = serde_json::from_value(json!(text)).unwrap();
            assert_eq!(state.as_str(), text);
            assert_eq!(state.to_string(), text);
            let owned = text.to_string();
            let borrowed: &str = &owned;
            assert!(<$name as PartialEq<str>>::eq(&state, borrowed));
            assert!(state == borrowed);
            assert!(state == owned);
            assert_eq!(serde_json::to_value(state).unwrap(), json!(text));
        }
        assert_eq!(<$name>::default().as_str(), "");
        assert!(serde_json::from_value::<$name>(json!(0)).is_err());
    };
}

#[test]
fn node_statuses_keep_their_wire_names_across_versions() {
    assert_wire_names!(ItemState, ["online", "initializing", "offline", "restarting"]);
    assert_wire_names!(BackendTypeName, ["FS", "Erasure", "Gateway"]);
}

#[test]
fn profiler_names_preserve_known_modes_and_runtime_specific_names() {
    let supported = [
        "cpu",
        "cpuio",
        "mem",
        "block",
        "mutex",
        "trace",
        "threads",
        "goroutines",
    ];
    assert_wire_names!(ProfilerType, supported.into_iter().chain(["heap"]));
    for mode in supported.into_iter().chain(["heap"]) {
        assert_eq!(ProfilerType::from(mode).as_str(), mode);
        assert_eq!(ProfilerType::from(mode.to_string()).as_str(), mode);
    }
}

#[test]
fn lock_information_preserves_elapsed_nanoseconds_and_sorts_oldest_first() {
    let mut locks: LockEntries = serde_json::from_value(json!([
        {"time": "2026-01-02T00:00:00Z", "resource": "reports/new.csv", "elapsed": 17, "type": "Write"},
        {"time": "2026-01-01T00:00:00Z", "resource": "reports/old.csv", "elapsed": 29, "type": "Read"}
    ]))
    .unwrap();
    locks[0].quorum = 3;
    locks.sort();
    assert_eq!(locks[0].resource, "reports/old.csv");
    assert_eq!(locks[0].elapsed, Duration::from_nanos(29));
    assert_eq!(serde_json::to_value(locks).unwrap()[1]["quorum"], 3);
}

#[test]
fn disk_and_gc_statistics_preserve_operation_times_and_omit_absent_counters() {
    let mut sample = ServerProperties {
        num_cpu: 12,
        gc_stats: Some(GCStats {
            last_gc: Timestamp::from_secs_nanos(1_700_000_000, 0),
            num_gc: 2,
            pause_total: Duration::from_nanos(45),
            pause: vec![Duration::from_nanos(18), Duration::from_nanos(27)],
            ..Default::default()
        }),
        ..Default::default()
    };
    let lookup = TimedAction {
        count: 4,
        acc_time: 31,
        min_time: 2,
        max_time: 12,
        ..Default::default()
    };
    assert_eq!(lookup.avg(), Duration::from_nanos(7));
    assert_eq!(TimedAction::default().avg(), Duration::ZERO);
    sample.disks.push(Disk {
        endpoint: "/srv/disk1".into(),
        local: true,
        metrics: Some(DiskMetrics {
            last_minute: [("ReadAll".into(), lookup)].into(),
            total_errors_timeout: 3,
            total_tokens: 2,
            ..Default::default()
        }),
        ..Default::default()
    });
    let wire = serde_json::to_value(&sample).unwrap();
    assert_eq!(wire["gc_stats"]["pause"], json!([18, 27]));
    assert_eq!(wire["drives"][0]["metrics"]["lastMinute"]["ReadAll"]["acc_time_ns"], 31);
    assert_eq!(wire["num_cpu"], 12);
    assert!(wire.get("go_max_procs").is_none());
    assert!(wire["drives"][0]["metrics"].get("totalWaiting").is_none());
    assert_eq!(serde_json::from_value::<ServerProperties>(wire).unwrap(), sample);
    assert!(serde_json::from_value::<GCStats>(json!({"pause": "45ns"})).is_err());
}

#[test]
fn node_collection_errors_keep_the_address_of_the_failing_collector() {
    let mut common = NodeCommon::default();
    let mut cpus = CPUs::default();
    let mut os = OSInfo::default();
    let mut memory = MemInfo::default();
    let mut partitions = Partitions::default();
    let mut network = NetInfo::default();
    let mut config = SysConfig::default();
    let mut services = SysServices::default();
    let mut errors = SysErrors::default();
    let mut process = ProcInfo::default();
    let collectors: [&mut dyn NodeInfo; 10] = [
        &mut common,
        &mut cpus,
        &mut os,
        &mut memory,
        &mut partitions,
        &mut network,
        &mut config,
        &mut services,
        &mut errors,
        &mut process,
    ];
    for collector in collectors {
        collector.set_addr("node-3.example:9000");
        collector.set_error("source unavailable");
        assert_eq!(collector.get_addr(), "node-3.example:9000");
    }
    assert_eq!(serde_json::to_value(errors).unwrap()["error"], "source unavailable");
    assert_eq!(serde_json::to_value(services).unwrap()["addr"], "node-3.example:9000");
    let empty = std::io::Error::other("");
    assert_eq!(wire_io_err("open", "/proc/cpuinfo", &empty), "open /proc/cpuinfo: ");
}

#[test]
fn health_info_sorts_setting_names_and_omits_unavailable_process_samples() {
    let config = SysConfig {
        config: [
            ("vm.overcommit_memory".into(), json!(1)),
            ("fs.file-max".into(), json!(262144)),
        ]
        .into(),
        ..Default::default()
    };
    let node = ServerInfo {
        srv_env_vars: [
            ("S3LITE_REGION".into(), "eu-west-1".into()),
            ("S3LITE_DOMAIN".into(), "storage.example".into()),
        ]
        .into(),
        ..Default::default()
    };
    let wire = serde_json::to_string(&config).unwrap();
    assert!(wire.contains(r#""config":{"fs.file-max":262144,"vm.overcommit_memory":1}"#));
    let wire = serde_json::to_string(&node).unwrap();
    assert!(wire.contains(r#""s3lite_env_vars":{"S3LITE_DOMAIN":"storage.example","S3LITE_REGION":"eu-west-1"}"#));

    let report = ProcInfo {
        pid: 240,
        mem_percent: 1.25,
        ..Default::default()
    };
    let wire = serde_json::to_value(report).unwrap();
    assert_eq!(wire["pid"], 240);
    assert_eq!(wire["mem_percent"], 1.25);
    assert!(wire.get("nice").is_none());
    assert!(
        serde_json::to_value(ProcInfo::default())
            .unwrap()
            .get("mem_percent")
            .is_none()
    );
}

#[test]
fn metric_requests_distinguish_an_overlap_from_all_requested_families() {
    let mut types = METRICS_CPU | METRICS_RUNTIME;
    types |= METRIC_NET;
    assert!(types.includes(METRICS_RUNTIME | METRIC_NET));
    assert!(!types.includes(METRICS_RUNTIME | METRICS_MEM));
    assert_eq!(types & (METRICS_RUNTIME | METRICS_MEM), METRICS_RUNTIME);
    assert_eq!(MetricType::from((1 << 7) | (1 << 9) | (1 << 5)), types);
}
