use s3lite_api::cmd::*;
use s3lite_types::cmd::*;
use s3lite_ports::cmd::*;
use s3lite_metacache::cmd::*;
use s3lite_msgp as msgp;
use s3lite_time::Timestamp;

/// A state of its own for a test (leaked: the constructors take `&'static`).
pub(super) fn own_state() -> &'static AppState {
    Box::leak(Box::new(AppState::new()))
}

/// msgp str
pub(super) fn msgp_str(text: &str) -> Vec<u8> {
    let mut out = Vec::new();
    let n = text.len();
    if n < 32 {
        out.push(0xa0 | n as u8);
    } else {
        out.push(0xd9);
        out.push(n as u8);
    }
    out.extend_from_slice(text.as_bytes());
    out
}

/// msgp time extension 5: i64 seconds, u32 nanoseconds
fn msgp_timestamp(secs: i64, ns: u32) -> Vec<u8> {
    let mut out = vec![0xc7, 12, 5];
    out.extend_from_slice(&secs.to_be_bytes());
    out.extend_from_slice(&ns.to_be_bytes());
    out
}

/// Go's zero time.Time{}: year 1
fn zero_t() -> Vec<u8> {
    msgp_timestamp(-62135596800, 0)
}

pub(super) fn cat(parts: &[&[u8]]) -> Vec<u8> {
    parts.iter().flat_map(|part| part.iter().copied()).collect()
}

#[test]
fn vols_info_is_an_array_of_3_tuples() {
    use chrono::TimeZone;
    let mut vols: VolsInfo = Vec::new();
    vols.push(VolInfo { name: "a".into(), created: chrono::Utc.timestamp_opt(1_700_000_000, 0).unwrap().into(), deleted: Default::default(), ..Default::default() });
    vols.push(VolInfo { name: "bb".into(), ..Default::default() });
    let got = vols_info_marshal_msg(&vols, Vec::new()).unwrap();
    let want = cat(&[&[0x92], &[0x93], &msgp_str("a"), &msgp_timestamp(1_700_000_000, 0), &zero_t(), &[0x93], &msgp_str("bb"), &zero_t(), &zero_t()]);
    assert_eq!(got, want);
    let mut back: VolsInfo = Vec::new();
    let rest = vols_info_unmarshal_msg(&mut back, &got).unwrap();
    assert!(rest.is_empty());
    assert_eq!(back.len(), 2);
    assert_eq!(back[0].name, "a");
    assert_eq!(back[0].created.timestamp(), 1_700_000_000);
    assert_eq!(back[1].name, "bb");
    assert_eq!(vols_info_marshal_msg(&back, Vec::new()).unwrap(), want);
    // wrong tuple size and a count larger than the data are errors, not panics
    assert!(vols_info_unmarshal_msg(&mut back, &[0x91, 0x92, 0xa1, b'a', 0xc0]).is_err());
    assert!(vols_info_unmarshal_msg(&mut back, &[0xdd, 0xff, 0xff, 0xff, 0xff]).is_err());
}

#[test]
fn rstats_nil_elements() {
    let mut z: Rstats = vec![None, Some(RebalanceStats::default())];
    let test_rstats_marshal_msg = rstats_marshal_msg(&z, Vec::new()).unwrap();
    let inner = RebalanceStats::default().marshal_msg(Vec::new()).unwrap();
    assert_eq!(test_rstats_marshal_msg, cat(&[&[0x92, 0xc0], &inner]));
    let mut back: Rstats = Vec::new();
    assert!(rstats_unmarshal_msg(&mut back, &test_rstats_marshal_msg).unwrap().is_empty());
    assert!(back[0].is_none() && back[1].is_some());
    z.clear();
    assert_eq!(rstats_marshal_msg(&z, Vec::new()).unwrap(), vec![0x90]);
}

#[test]
fn local_lock_map_bytes() {
    let mut local_lock_map: LocalLockMap = Default::default();
    let li = LockRequesterInfo { name: "bucket/obj".into(), writer: true, uid: "u1".into(), timestamp: 5, ..Default::default() };
    local_lock_map.insert("bucket/obj".into(), vec![li.clone()]);
    let got = local_lock_map_marshal_msg(&local_lock_map, Vec::new()).unwrap();
    let want = cat(&[&[0x81], &msgp_str("bucket/obj"), &[0x91], &li.marshal_msg(Vec::new()).unwrap()]);
    assert_eq!(got, want);
    let mut back: LocalLockMap = Default::default();
    assert!(local_lock_map_unmarshal_msg(&mut back, &got).unwrap().is_empty());
    assert_eq!(back["bucket/obj"].len(), 1);
    assert_eq!(back["bucket/obj"][0].uid, "u1");
    // a huge element count over a few bytes must not allocate
    assert!(local_lock_map_unmarshal_msg(&mut back, &cat(&[&[0x81], &msgp_str("k"), &[0xdd, 0xff, 0xff, 0xff, 0xff]])).is_err());
}

#[test]
fn walk_options_bytes_follow_the_go_body() {
    let walk_options = WalkOptions { marker: "m".into(), latest_only: true, ask_disks: "strict".into(), versions_sort: 1, limit: 5, ..Default::default() };
    let got = walk_options.marshal_msg(Vec::new()).unwrap();
    let want = cat(&[&[0x85], &msgp_str("Marker"), &msgp_str("m"), &msgp_str("LatestOnly"), &[0xc3], &msgp_str("AskDisks"), &msgp_str("strict"), &msgp_str("VersionsSort"), &[0x01], &msgp_str("Limit"), &[0x05]]);
    assert_eq!(got, want);
    let mut back = WalkOptions::default();
    assert!(back.unmarshal_msg(&got).unwrap().is_empty());
    assert_eq!((back.marker.as_str(), back.latest_only, back.ask_disks.as_str(), back.versions_sort, back.limit), ("m", true, "strict", 1, 5));
}

#[test]
fn scalar_aliases() {
    let test_backend_type_marshal_msg = backend_type_marshal_msg(&2, Vec::new()).unwrap();
    assert_eq!(test_backend_type_marshal_msg, vec![0x02]);
    let mut z: BackendType = 0;
    assert!(backend_type_unmarshal_msg(&mut z, &test_backend_type_marshal_msg).unwrap().is_empty());
    assert_eq!(z, 2);
    // Go AppendInt writes a positive value with the signed markers
    assert_eq!(backend_type_marshal_msg(&300, Vec::new()).unwrap(), vec![0xd1, 0x01, 0x2c]);
    assert_eq!(scan_status_marshal_msg(&3, Vec::new()).unwrap(), vec![0x03]);
    assert_eq!(walk_versions_sort_order_marshal_msg(&200, Vec::new()).unwrap(), vec![0xcc, 200]);
    assert_eq!(r_metric_name_marshal_msg(&"Large".to_string(), Vec::new()).unwrap(), msgp_str("Large"));
}

#[test]
fn bucket_stats_inline_layout() {
    // BucketStats: the Go generator writes QueueStats (ReplicationQueueStats) inline as map{Nodes, Uptime}
    let state = BucketStats::default();
    let got = state.marshal_msg(Vec::new()).unwrap();
    let want = cat(&[
        &[0x84],
        &msgp_str("Uptime"), &[0x00],
        &msgp_str("ReplicationStats"), &BucketReplicationStats::default().marshal_msg(Vec::new()).unwrap(),
        &msgp_str("QueueStats"), &[0x82], &msgp_str("Nodes"), &[0x90], &msgp_str("Uptime"), &[0x00],
        &msgp_str("ProxyStats"), &ProxyMetric::default().marshal_msg(Vec::new()).unwrap(),
    ]);
    assert_eq!(got, want);
    // and it is what ReplicationQueueStats writes on its own
    let encoded = ReplicationQueueStats::default().marshal_msg(Vec::new()).unwrap();
    assert_eq!(encoded, cat(&[&[0x82], &msgp_str("Nodes"), &[0x90], &msgp_str("Uptime"), &[0x00]]));

    // BucketStatsMap: map of 2
    let mut bucket_stats_map = BucketStatsMap::default();
    bucket_stats_map.stats.insert("b1".into(), BucketStats::default());
    let stats_map_encoded = bucket_stats_map.marshal_msg(Vec::new()).unwrap();
    assert_eq!(stats_map_encoded, cat(&[&[0x82], &msgp_str("Stats"), &[0x81], &msgp_str("b1"), &want, &msgp_str("Timestamp"), &zero_t()]));
    let mut back = BucketStatsMap::default();
    assert!(back.unmarshal_msg(&stats_map_encoded).unwrap().is_empty());
    assert_eq!(back.stats.len(), 1);
    assert_eq!(back.marshal_msg(Vec::new()).unwrap(), stats_map_encoded);
}

fn bytes_contain(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|window| window == needle)
}

fn filled_replication_stat() -> BucketReplicationStat {
    let mut state = BucketReplicationStat::default();
    state.replicated_size = 10;
    state.replica_size = 20;
    state.replicated_count = 3;
    state.pending_count = 7;
    state.failed.totals.count = 2.0;
    state.failed.err_counts.insert("AccessDenied".into(), 4);
    state
}

fn assert_replication_stat_layout(state: &BucketReplicationStat) {
    let encoded = state.marshal_msg(Vec::new()).unwrap();
    // map of 14, first key ReplicatedSize, Latency inlined as map{UploadHistogram}
    assert_eq!(&encoded[..1 + 15], &cat(&[&[0x8e], &msgp_str("ReplicatedSize")])[..]);
    let hist = state.latency.upload_histogram.marshal_msg(Vec::new()).unwrap();
    let needle = cat(&[&msgp_str("Latency"), &[0x81], &msgp_str("UploadHistogram"), &hist]);
    assert!(bytes_contain(&encoded, &needle), "Latency map not inlined as in the Go body");
    let mut back = BucketReplicationStat::default();
    assert!(back.unmarshal_msg(&encoded).unwrap().is_empty());
    assert_eq!((back.replicated_size, back.replica_size, back.replicated_count, back.pending_count), (10, 20, 3, 7));
    assert_eq!(back.failed.err_counts["AccessDenied"], 4);
    assert_eq!(back.failed.totals.count, 2.0);
    assert_eq!(back.marshal_msg(Vec::new()).unwrap(), encoded);
}

fn assert_replication_stats_roundtrip(state: BucketReplicationStat) {
    let mut rs = BucketReplicationStats::default();
    rs.stats.insert("arn:x".into(), state);
    rs.replica_size = 99;
    let encoded = rs.marshal_msg(Vec::new()).unwrap();
    assert_eq!(encoded[0], 0x8b);
    let mut back = BucketReplicationStats::default();
    assert!(back.unmarshal_msg(&encoded).unwrap().is_empty());
    assert_eq!(back.stats["arn:x"].replicated_size, 10);
    assert_eq!(back.replica_size, 99);
    assert_eq!(back.marshal_msg(Vec::new()).unwrap(), encoded);
}

fn assert_nil_replication_stat_entry_fails_cleanly() {
    // a nil *BucketReplicationStat is dropped
    let nil_entry = cat(&[&[0x8b], &msgp_str("Stats"), &[0x81], &msgp_str("k"), &[0xc0]]);
    let mut z = BucketReplicationStats::default();
    // header says 11 entries, only 1 given: the decoder must fail cleanly, not panic
    assert!(z.unmarshal_msg(&nil_entry).is_err());
}

#[test]
fn bucket_replication_stat_layout_and_roundtrip() {
    let state = filled_replication_stat();
    assert_replication_stat_layout(&state);
    assert_replication_stats_roundtrip(state);
    assert_nil_replication_stat_entry_fails_cleanly();
}

/// newSRStats spawns the EWMA ticker task (needs a runtime): the codec test builds the struct itself
pub(super) fn bare_sr_stats() -> SRStats {
    use std::sync::atomic::AtomicI64;
    use std::sync::Arc;
    SRStats {
        replica_size: Arc::new(AtomicI64::new(0)),
        replica_count: Arc::new(AtomicI64::new(0)),
        status_by_deployment: Arc::new(parking_lot::RwLock::new(std::collections::HashMap::new())),
        moving_avg_ticker: std::time::Duration::ZERO,
        lock: Arc::new(parking_lot::RwLock::new(())),
    }
}

pub(super) fn build_sr_metric() -> SRMetric {
    let mut sr_metric = SRMetric::default();
    sr_metric.deployment_id = "dep".into();
    sr_metric.endpoint = "http://x".into();
    sr_metric.total_downtime = std::time::Duration::from_secs(3);
    sr_metric.online = true;
    sr_metric.replicated_size = 11;
    sr_metric.latency.curr = std::time::Duration::from_millis(5);
    sr_metric
}

pub(super) fn assert_sr_metric_roundtrip(sr_metric: &SRMetric) {
    let encoded = sr_metric.marshal_msg(Vec::new()).unwrap();
    // map of 9: DeploymentID, Endpoint, TotalDowntime(int64 ns), LastOnline, Online, Latency, ...
    assert_eq!(&encoded[..1 + 13], &cat(&[&[0x89], &msgp_str("DeploymentID")])[..]);
    // 3_000_000_000 ns > i32::MAX: msgp AppendInt64 writes an int64 marker
    let want_dt64 = cat(&[&msgp_str("TotalDowntime"), &[0xd3, 0, 0, 0, 0, 0xb2, 0xd0, 0x5e, 0x00]]);
    assert!(bytes_contain(&encoded, &want_dt64), "TotalDowntime not an int64 duration");
    let mut back = SRMetric::default();
    assert!(back.unmarshal_msg(&encoded).unwrap().is_empty());
    assert_eq!((back.deployment_id.as_str(), back.online, back.replicated_size), ("dep", true, 11));
    assert_eq!(back.total_downtime, std::time::Duration::from_secs(3));
    assert_eq!(back.latency.curr, std::time::Duration::from_millis(5));
    assert_eq!(back.marshal_msg(Vec::new()).unwrap(), encoded);
}

pub(super) fn assert_sr_metrics_summary_roundtrip(sr_metric: SRMetric) {
    let mut sum = SRMetricsSummary::default();
    sum.replica_count = 4;
    sum.metrics.insert("dep".into(), sr_metric);
    let encoded = sum.marshal_msg(Vec::new()).unwrap();
    assert_eq!(&encoded[..1 + 14], &cat(&[&[0x87], &msgp_str("ActiveWorkers")])[..]);
    let mut back = SRMetricsSummary::default();
    assert!(back.unmarshal_msg(&encoded).unwrap().is_empty());
    assert_eq!(back.replica_count, 4);
    assert_eq!(back.metrics["dep"].endpoint, "http://x");
}
