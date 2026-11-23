//! Tests for the msgp types that are ported by hand (DOS-83 M2b): VolsInfo, rstats, localLockMap, metacache,
//! WalkOptions, the bucket/site replication stats, the Prometheus metric types, TierConfigMgr and the
//! scalar aliases. The expected bytes are DERIVED from the Go `*_gen.go` bodies (map sizes and key order as
//! the generated MarshalMsg writes them, tinylib encodings of the values), they are not captured from a running
//! Go server: no fixture of these types ships in go-src. The admin_types types (TimedErrStats, RStat, LatencyStat,
//! TierConfig) come from the madmin-go module, which is not in go-src: their wire names are UNVERIFIED.
use s3lite_time::Timestamp;
use s3lite_api::cmd::*;
use s3lite_types::cmd::*;
use s3lite_ports::cmd::*;
use s3lite_metacache::cmd::*;
use s3lite_msgp as msgp;

/// A state of its own for a test (leaked: the constructors take `&'static`).
fn own_state() -> &'static AppState {
    Box::leak(Box::new(AppState::new()))
}

/// msgp str
fn msgp_str(text: &str) -> Vec<u8> {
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

fn cat(parts: &[&[u8]]) -> Vec<u8> {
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
fn bare_sr_stats() -> SRStats {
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

fn build_sr_metric() -> SRMetric {
    let mut sr_metric = SRMetric::default();
    sr_metric.deployment_id = "dep".into();
    sr_metric.endpoint = "http://x".into();
    sr_metric.total_downtime = std::time::Duration::from_secs(3);
    sr_metric.online = true;
    sr_metric.replicated_size = 11;
    sr_metric.latency.curr = std::time::Duration::from_millis(5);
    sr_metric
}

fn assert_sr_metric_roundtrip(sr_metric: &SRMetric) {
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

fn assert_sr_metrics_summary_roundtrip(sr_metric: SRMetric) {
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

fn assert_sr_stats_roundtrip() {
    use std::sync::atomic::Ordering;
    let state = bare_sr_stats();
    state.replica_size.store(8, Ordering::SeqCst);
    state.replica_count.store(2, Ordering::SeqCst);
    state.status_by_deployment.write().insert("dep".into(), SRStatus::default());
    let encoded = state.marshal_msg(Vec::new()).unwrap();
    assert_eq!(&encoded[..1 + 12], &cat(&[&[0x83], &msgp_str("ReplicaSize")])[..]);
    let mut back = bare_sr_stats();
    assert!(back.unmarshal_msg(&encoded).unwrap().is_empty());
    assert_eq!(back.replica_size.load(Ordering::SeqCst), 8);
    assert_eq!(back.replica_count.load(Ordering::SeqCst), 2);
    assert!(back.status_by_deployment.read().contains_key("dep"));
}

#[test]
fn site_replication_types() {
    let sr_metric = build_sr_metric();
    assert_sr_metric_roundtrip(&sr_metric);
    assert_sr_metrics_summary_roundtrip(sr_metric);
    assert_sr_stats_roundtrip();
}

fn assert_metric_description_roundtrip() -> MetricDescription {
    let metric_description = MetricDescription { namespace: "minio".into(), subsystem: "s3".into(), name: "requests".into(), help: "h".into(), type_: "counterMetric".into() };
    let description_encoded = metric_description.marshal_msg(Vec::new()).unwrap();
    assert_eq!(description_encoded, cat(&[&[0x85], &msgp_str("Namespace"), &msgp_str("minio"), &msgp_str("Subsystem"), &msgp_str("s3"), &msgp_str("Name"), &msgp_str("requests"), &msgp_str("Help"), &msgp_str("h"), &msgp_str("Type"), &msgp_str("counterMetric")]));
    let mut back = MetricDescription::default();
    assert!(back.unmarshal_msg(&description_encoded).unwrap().is_empty());
    assert_eq!(back, metric_description);
    metric_description
}

fn assert_metric_v2_roundtrip(metric_description: MetricDescription) {
    let mut metric_v2 = MetricV2::default();
    metric_v2.description = metric_description;
    metric_v2.value = 1.5;
    metric_v2.static_labels.insert("a".into(), "b".into());
    metric_v2.histogram.insert("le1".into(), 7);
    let description_encoded = metric_v2.marshal_msg(Vec::new()).unwrap();
    assert_eq!(&description_encoded[..1 + 12], &cat(&[&[0x86], &msgp_str("Description")])[..]);
    let mut back = MetricV2::default();
    assert!(back.unmarshal_msg(&description_encoded).unwrap().is_empty());
    assert_eq!((back.value, back.static_labels["a"].as_str(), back.histogram["le1"]), (1.5, "b", 7));
}

fn assert_metrics_group_v2_roundtrip() {
    let metrics_group_v2 = MetricsGroupV2 { cache_interval: std::time::Duration::from_secs(1), metrics_group_opts: MetricsGroupOpts { depend_global_object_api: true, bucket_only: true, ..Default::default() }, ..Default::default() };
    let description_encoded = metrics_group_v2.marshal_msg(Vec::new()).unwrap();
    assert_eq!(&description_encoded[..1 + 14], &cat(&[&[0x82], &msgp_str("cacheInterval")])[..]);
    let mut back = MetricsGroupV2::default();
    assert!(back.unmarshal_msg(&description_encoded).unwrap().is_empty());
    assert_eq!(back.cache_interval, std::time::Duration::from_secs(1));
    assert!(back.metrics_group_opts.depend_global_object_api && back.metrics_group_opts.bucket_only && !back.metrics_group_opts.depend_global_kms);
}

fn assert_metric_name_roundtrip() {
    let mut n: MetricName = "x".into();
    let description_encoded = metric_name_marshal_msg(&n, Vec::new()).unwrap();
    assert_eq!(description_encoded, msgp_str("x"));
    assert!(metric_name_unmarshal_msg(&mut n, &msgp_str("hello")).unwrap().is_empty());
    assert_eq!(n, "hello");
}

#[test]
fn metrics_v2_types() {
    let metric_description = assert_metric_description_roundtrip();
    assert_metric_v2_roundtrip(metric_description);
    assert_metrics_group_v2_roundtrip();
    assert_metric_name_roundtrip();
}

fn encode_warm_tier_mgr() -> Vec<u8> {
    let mgr = tier_manager_over(own_state());
    let mut tc = s3lite_admin_types::TierConfig::default();
    tc.version = "v1".into();
    tc.type_ = s3lite_admin_types::TierType(1);
    tc.name = "WARM".into();
    tc.s3 = Some(s3lite_admin_types::TierS3 { name: "WARM".into(), endpoint: "https://s3.example".into(), bucket: "b".into(), prefix: "p".into(), ..Default::default() });
    mgr.tiers.write().insert("WARM".into(), tc);
    let encoded = mgr.marshal_msg(Vec::new()).unwrap();
    // map of 1, key "Tiers" (the previous stand-in wrote the json spelling "tiers")
    assert_eq!(&encoded[..7], &cat(&[&[0x81], &msgp_str("Tiers")])[..]);
    encoded
}

fn assert_warm_tier_decodes(encoded: &[u8]) {
    let other = tier_manager_over(own_state());
    assert!(other.unmarshal_msg(encoded).unwrap().is_empty());
    let tiers = other.tiers.read();
    let got = &tiers["WARM"];
    assert_eq!((got.version.as_str(), got.name.as_str(), got.type_.0), ("v1", "WARM", 1));
    assert_eq!(got.s3.as_ref().unwrap().endpoint, "https://s3.example");
    assert!(got.azure.is_none() && got.gcs.is_none() && got.srv.is_none());
    drop(tiers);
    // re-encoding the decoded manager is stable
    assert_eq!(other.marshal_msg(Vec::new()).unwrap(), encoded);
}

fn assert_go_spelled_tier_config_decodes() {
    // A Go writer that spells every key (no omitempty), including nil pointers, decodes the same
    let full = cat(&[
        &[0x81], &msgp_str("Tiers"), &[0x81], &msgp_str("COLD"),
        &[0x87], &msgp_str("Version"), &msgp_str("v1"), &msgp_str("Type"), &[0x02], &msgp_str("Name"), &msgp_str("COLD"),
        &msgp_str("S3"), &[0xc0], &msgp_str("Azure"), &[0x82], &msgp_str("Name"), &msgp_str("COLD"), &msgp_str("Bucket"), &msgp_str("c"),
        &msgp_str("GCS"), &[0xc0], &msgp_str("MinIO"), &[0xc0],
    ]);
    let tier_config_mgr = tier_manager_over(own_state());
    assert!(tier_config_mgr.unmarshal_msg(&full).unwrap().is_empty());
    let tiers = tier_config_mgr.tiers.read();
    assert_eq!(tiers["COLD"].type_.0, 2);
    assert!(tiers["COLD"].s3.is_none());
    assert_eq!(tiers["COLD"].azure.as_ref().unwrap().bucket, "c");
    drop(tiers);
}

fn assert_tier_config_hostile_input_is_an_error(encoded: &[u8]) {
    // truncated and hostile input: an error, never a panic
    for cut in 0..encoded.len() {
        let _ = tier_manager_over(own_state()).unmarshal_msg(&encoded[..cut]);
    }
    assert!(tier_manager_over(own_state()).unmarshal_msg(&cat(&[&[0x81], &msgp_str("Tiers"), &[0xdf, 0xff, 0xff, 0xff, 0xff]])).is_err());
}

#[test]
fn tier_config_mgr_uses_the_go_key() {
    let encoded = encode_warm_tier_mgr();
    assert_warm_tier_decodes(&encoded);
    assert_go_spelled_tier_config_decodes();
    assert_tier_config_hostile_input_is_an_error(&encoded);
}

#[test]
fn legacy_usage_cache_entries_are_tuples() {
    // dataUsageEntryV2: array(4) {Size int64, Objects uint64, ObjSizes [dataUsageBucketLen]uint64, Children array of str}
    let mut out = vec![0x94, 0x0a, 0x03];
    let n = SizeHistogram::default().0.len();
    out.push(0xdc);
    out.extend_from_slice(&(n as u16).to_be_bytes());
    out.extend(std::iter::repeat_n(0u8, n));
    out.extend_from_slice(&[0x91]);
    out.extend_from_slice(&msgp_str("child"));
    let mut data_usage_entry_v2 = DataUsageEntryV2::default();
    assert!(data_usage_entry_v2.unmarshal_msg(&out).unwrap().is_empty());
    assert_eq!((data_usage_entry_v2.size, data_usage_entry_v2.objects), (10, 3));
    assert!(data_usage_entry_v2.children.contains("child"));
    // the same bytes as a V4 entry (Children first) are a type error, not a panic
    assert!(DataUsageEntryV4::default().unmarshal_msg(&out).is_err());
}

// ---- byte-safe strings ----

/// deterministic xorshift generator for the pseudo random inputs
struct XorShift {
    state: u64,
}

impl XorShift {
    fn next_value(&mut self) -> u64 {
        self.state ^= self.state << 13;
        self.state ^= self.state >> 7;
        self.state ^= self.state << 17;
        self.state
    }
}

/// one byte, biased towards high bytes and the escape marker bytes (EF B7 90)
fn random_input_byte(rng: &mut XorShift) -> u8 {
    match rng.next_value() % 6 {
        0 => 0xef,
        1 => 0xb7,
        2 => 0x90,
        3 => (rng.next_value() % 256) as u8,
        4 => 0x80 | (rng.next_value() % 64) as u8,
        _ => b'a' + (rng.next_value() % 26) as u8,
    }
}

fn random_go_string_input(rng: &mut XorShift, index: i32) -> Vec<u8> {
    let len = (rng.next_value() % 24) as usize;
    let mut input: Vec<u8> = (0..len).map(|_| random_input_byte(rng)).collect();
    if index % 7 == 0 {
        input.extend_from_slice("héllo €".as_bytes());
    }
    input
}

fn assert_go_string_round_trip(input: &[u8]) {
    let state = msgp::go_string_from_bytes(input);
    assert_eq!(&msgp::go_string_to_bytes(&state)[..], input, "round trip of {input:02x?}");
    // and through the msgp string encoding
    let enc = msgp::append_string_from_bytes(Vec::new(), input);
    let (dec, rest) = msgp::read_string_bytes(&enc).unwrap();
    assert!(rest.is_empty());
    assert_eq!(dec, state);
    assert_eq!(msgp::append_string(Vec::new(), &dec), enc, "re-encoded bytes differ for {input:02x?}");
}

#[test]
fn go_string_bytes_roundtrip_for_any_bytes() {
    // deterministic pseudo random inputs, biased towards high bytes and the escape marker bytes (EF B7 90)
    let mut rng = XorShift { state: 0x9e3779b97f4a7c15 };
    for i in 0..20000 {
        let input = random_go_string_input(&mut rng, i);
        assert_go_string_round_trip(&input);
    }
    // valid UTF-8 without the marker is untouched
    assert_eq!(msgp::go_string_from_bytes("plain é€".as_bytes()), "plain é€");
}

#[test]
fn non_utf8_user_metadata_survives_xl_meta() {
    // xl.meta written by Go with a MetaUser value that is not UTF-8 (a Go string holds any bytes)
    let raw: &[u8] = &[b'a', 0xff, 0xfe, b'z', 0xc3];
    let mut xl_meta_v2_object = XlMetaV2Object::default();
    xl_meta_v2_object.meta_user.insert("x-amz-meta-bin".to_string(), msgp::go_string_from_bytes(raw));
    let mut xl_meta_v2_version = XlMetaV2Version::default();
    xl_meta_v2_version.type_ = OBJECT_TYPE;
    xl_meta_v2_version.object_v2 = Some(Box::new(xl_meta_v2_object));
    let encoded = xl_meta_v2_version.marshal_msg(Vec::new()).unwrap();
    // the bytes of the value are on the wire untouched: str(5) a ff fe z c3
    let needle = [0xa5, b'a', 0xff, 0xfe, b'z', 0xc3];
    assert!(encoded.windows(needle.len()).any(|w| w == needle), "the raw bytes are not on the wire");
    let mut back = XlMetaV2Version::default();
    assert!(back.unmarshal_msg(&encoded).unwrap().is_empty());
    assert_eq!(back.marshal_msg(Vec::new()).unwrap(), encoded);
    let file_info = back.to_file_info("bucket", "obj", true);
    if let Ok(file_info) = file_info {
        assert_eq!(&msgp::go_string_to_bytes(&file_info.metadata["x-amz-meta-bin"])[..], raw);
    }
    // the signature hashes the Go bytes, not the escaped spelling
    let h1 = back.header();
    let mut other = XlMetaV2Version::default();
    other.unmarshal_msg(&encoded).unwrap();
    assert_eq!(other.header().signature, h1.signature);
}

// ---- Go zero time in JSON and in formatted text ----

#[derive(serde::Serialize, serde::Deserialize, Default, PartialEq, Debug)]
struct GoTimeField {
    #[serde(rename = "t", with = "s3lite_time::go_json")]
    timestamp: Timestamp,
}

#[test]
fn unset_time_reads_like_go_zero_time() {
    use chrono::TimeZone;
    // JSON: an unset value is Go's zero time, year 1, and year 1 reads back as unset
    assert_eq!(serde_json::to_string(&GoTimeField::default()).unwrap(), r#"{"t":"0001-01-01T00:00:00Z"}"#);
    let back: GoTimeField = serde_json::from_str(r#"{"t":"0001-01-01T00:00:00Z"}"#).unwrap();
    assert_eq!(back, GoTimeField::default());
    // a real time uses Go's RFC3339Nano spelling (no trailing zeros of the fraction)
    let w = GoTimeField { timestamp: chrono::Utc.timestamp_opt(1_700_000_000, 120_000_000).unwrap().into() };
    assert_eq!(serde_json::to_string(&w).unwrap(), r#"{"t":"2023-11-14T22:13:20.12Z"}"#);
    let w = GoTimeField { timestamp: chrono::Utc.timestamp_opt(1_700_000_000, 0).unwrap().into() };
    assert_eq!(serde_json::to_string(&w).unwrap(), r#"{"t":"2023-11-14T22:13:20Z"}"#);
    // only year 1 is zero: the unix epoch (Go's timeSentinel) and the 1970 sentinel of xl.meta v0 are real times
    assert!(msgp::time_is_go_zero(&Timestamp::default()));
    assert!(!msgp::time_is_go_zero(&Timestamp::epoch()));
    assert!(!msgp::time_is_go_zero(&chrono::Utc.timestamp_opt(0, 1).unwrap().into()));
}

fn tier_manager_over(app: &'static AppState) -> TierConfigMgr {
    new_tier_config_mgr(&app.repl, app.host_ports())
}
