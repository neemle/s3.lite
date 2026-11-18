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
fn s(v: &str) -> Vec<u8> {
    let mut o = Vec::new();
    let n = v.len();
    if n < 32 {
        o.push(0xa0 | n as u8);
    } else {
        o.push(0xd9);
        o.push(n as u8);
    }
    o.extend_from_slice(v.as_bytes());
    o
}

/// msgp time extension 5: i64 seconds, u32 nanoseconds
fn t(secs: i64, ns: u32) -> Vec<u8> {
    let mut o = vec![0xc7, 12, 5];
    o.extend_from_slice(&secs.to_be_bytes());
    o.extend_from_slice(&ns.to_be_bytes());
    o
}

/// Go's zero time.Time{}: year 1
fn zero_t() -> Vec<u8> {
    t(-62135596800, 0)
}

fn cat(parts: &[&[u8]]) -> Vec<u8> {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

#[test]
fn vols_info_is_an_array_of_3_tuples() {
    use chrono::TimeZone;
    let mut v: VolsInfo = Vec::new();
    v.push(VolInfo { name: "a".into(), created: chrono::Utc.timestamp_opt(1_700_000_000, 0).unwrap().into(), deleted: Default::default(), ..Default::default() });
    v.push(VolInfo { name: "bb".into(), ..Default::default() });
    let got = vols_info_marshal_msg(&v, Vec::new()).unwrap();
    let want = cat(&[&[0x92], &[0x93], &s("a"), &t(1_700_000_000, 0), &zero_t(), &[0x93], &s("bb"), &zero_t(), &zero_t()]);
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
    let b = rstats_marshal_msg(&z, Vec::new()).unwrap();
    let inner = RebalanceStats::default().marshal_msg(Vec::new()).unwrap();
    assert_eq!(b, cat(&[&[0x92, 0xc0], &inner]));
    let mut back: Rstats = Vec::new();
    assert!(rstats_unmarshal_msg(&mut back, &b).unwrap().is_empty());
    assert!(back[0].is_none() && back[1].is_some());
    z.clear();
    assert_eq!(rstats_marshal_msg(&z, Vec::new()).unwrap(), vec![0x90]);
}

#[test]
fn local_lock_map_bytes() {
    let mut m: LocalLockMap = Default::default();
    let li = LockRequesterInfo { name: "bucket/obj".into(), writer: true, uid: "u1".into(), timestamp: 5, ..Default::default() };
    m.insert("bucket/obj".into(), vec![li.clone()]);
    let got = local_lock_map_marshal_msg(&m, Vec::new()).unwrap();
    let want = cat(&[&[0x81], &s("bucket/obj"), &[0x91], &li.marshal_msg(Vec::new()).unwrap()]);
    assert_eq!(got, want);
    let mut back: LocalLockMap = Default::default();
    assert!(local_lock_map_unmarshal_msg(&mut back, &got).unwrap().is_empty());
    assert_eq!(back["bucket/obj"].len(), 1);
    assert_eq!(back["bucket/obj"][0].uid, "u1");
    // a huge element count over a few bytes must not allocate
    assert!(local_lock_map_unmarshal_msg(&mut back, &cat(&[&[0x81], &s("k"), &[0xdd, 0xff, 0xff, 0xff, 0xff]])).is_err());
}

#[test]
fn walk_options_bytes_follow_the_go_body() {
    let o = WalkOptions { marker: "m".into(), latest_only: true, ask_disks: "strict".into(), versions_sort: 1, limit: 5, ..Default::default() };
    let got = o.marshal_msg(Vec::new()).unwrap();
    let want = cat(&[&[0x85], &s("Marker"), &s("m"), &s("LatestOnly"), &[0xc3], &s("AskDisks"), &s("strict"), &s("VersionsSort"), &[0x01], &s("Limit"), &[0x05]]);
    assert_eq!(got, want);
    let mut back = WalkOptions::default();
    assert!(back.unmarshal_msg(&got).unwrap().is_empty());
    assert_eq!((back.marker.as_str(), back.latest_only, back.ask_disks.as_str(), back.versions_sort, back.limit), ("m", true, "strict", 1, 5));
}

#[test]
fn scalar_aliases() {
    let b = backend_type_marshal_msg(&2, Vec::new()).unwrap();
    assert_eq!(b, vec![0x02]);
    let mut z: BackendType = 0;
    assert!(backend_type_unmarshal_msg(&mut z, &b).unwrap().is_empty());
    assert_eq!(z, 2);
    // Go AppendInt writes a positive value with the signed markers
    assert_eq!(backend_type_marshal_msg(&300, Vec::new()).unwrap(), vec![0xd1, 0x01, 0x2c]);
    assert_eq!(scan_status_marshal_msg(&3, Vec::new()).unwrap(), vec![0x03]);
    assert_eq!(walk_versions_sort_order_marshal_msg(&200, Vec::new()).unwrap(), vec![0xcc, 200]);
    assert_eq!(r_metric_name_marshal_msg(&"Large".to_string(), Vec::new()).unwrap(), s("Large"));
}

#[test]
fn bucket_stats_inline_layout() {
    // BucketStats: the Go generator writes QueueStats (ReplicationQueueStats) inline as map{Nodes, Uptime}
    let state = BucketStats::default();
    let got = state.marshal_msg(Vec::new()).unwrap();
    let want = cat(&[
        &[0x84],
        &s("Uptime"), &[0x00],
        &s("ReplicationStats"), &BucketReplicationStats::default().marshal_msg(Vec::new()).unwrap(),
        &s("QueueStats"), &[0x82], &s("Nodes"), &[0x90], &s("Uptime"), &[0x00],
        &s("ProxyStats"), &ProxyMetric::default().marshal_msg(Vec::new()).unwrap(),
    ]);
    assert_eq!(got, want);
    // and it is what ReplicationQueueStats writes on its own
    let q = ReplicationQueueStats::default().marshal_msg(Vec::new()).unwrap();
    assert_eq!(q, cat(&[&[0x82], &s("Nodes"), &[0x90], &s("Uptime"), &[0x00]]));

    // BucketStatsMap: map of 2
    let mut m = BucketStatsMap::default();
    m.stats.insert("b1".into(), BucketStats::default());
    let b = m.marshal_msg(Vec::new()).unwrap();
    assert_eq!(b, cat(&[&[0x82], &s("Stats"), &[0x81], &s("b1"), &want, &s("Timestamp"), &zero_t()]));
    let mut back = BucketStatsMap::default();
    assert!(back.unmarshal_msg(&b).unwrap().is_empty());
    assert_eq!(back.stats.len(), 1);
    assert_eq!(back.marshal_msg(Vec::new()).unwrap(), b);
}

#[test]
fn bucket_replication_stat_layout_and_roundtrip() {
    let mut state = BucketReplicationStat::default();
    state.replicated_size = 10;
    state.replica_size = 20;
    state.replicated_count = 3;
    state.pending_count = 7;
    state.failed.totals.count = 2.0;
    state.failed.err_counts.insert("AccessDenied".into(), 4);
    let b = state.marshal_msg(Vec::new()).unwrap();
    // map of 14, first key ReplicatedSize, Latency inlined as map{UploadHistogram}
    assert_eq!(&b[..1 + 15], &cat(&[&[0x8e], &s("ReplicatedSize")])[..]);
    let hist = state.latency.upload_histogram.marshal_msg(Vec::new()).unwrap();
    let needle = cat(&[&s("Latency"), &[0x81], &s("UploadHistogram"), &hist]);
    assert!(b.windows(needle.len()).any(|w| w == &needle[..]), "Latency map not inlined as in the Go body");
    let mut back = BucketReplicationStat::default();
    assert!(back.unmarshal_msg(&b).unwrap().is_empty());
    assert_eq!((back.replicated_size, back.replica_size, back.replicated_count, back.pending_count), (10, 20, 3, 7));
    assert_eq!(back.failed.err_counts["AccessDenied"], 4);
    assert_eq!(back.failed.totals.count, 2.0);
    assert_eq!(back.marshal_msg(Vec::new()).unwrap(), b);

    let mut rs = BucketReplicationStats::default();
    rs.stats.insert("arn:x".into(), state);
    rs.replica_size = 99;
    let b = rs.marshal_msg(Vec::new()).unwrap();
    assert_eq!(b[0], 0x8b);
    let mut back = BucketReplicationStats::default();
    assert!(back.unmarshal_msg(&b).unwrap().is_empty());
    assert_eq!(back.stats["arn:x"].replicated_size, 10);
    assert_eq!(back.replica_size, 99);
    assert_eq!(back.marshal_msg(Vec::new()).unwrap(), b);
    // a nil *BucketReplicationStat is dropped
    let nil_entry = cat(&[&[0x8b], &s("Stats"), &[0x81], &s("k"), &[0xc0]]);
    let mut z = BucketReplicationStats::default();
    // header says 11 entries, only 1 given: the decoder must fail cleanly, not panic
    assert!(z.unmarshal_msg(&nil_entry).is_err());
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

#[test]
fn site_replication_types() {
    use std::sync::atomic::Ordering;
    let mut m = SRMetric::default();
    m.deployment_id = "dep".into();
    m.endpoint = "http://x".into();
    m.total_downtime = std::time::Duration::from_secs(3);
    m.online = true;
    m.replicated_size = 11;
    m.latency.curr = std::time::Duration::from_millis(5);
    let b = m.marshal_msg(Vec::new()).unwrap();
    // map of 9: DeploymentID, Endpoint, TotalDowntime(int64 ns), LastOnline, Online, Latency, ...
    assert_eq!(&b[..1 + 13], &cat(&[&[0x89], &s("DeploymentID")])[..]);
    // 3_000_000_000 ns > i32::MAX: msgp AppendInt64 writes an int64 marker
    let want_dt64 = cat(&[&s("TotalDowntime"), &[0xd3, 0, 0, 0, 0, 0xb2, 0xd0, 0x5e, 0x00]]);
    assert!(b.windows(want_dt64.len()).any(|w| w == &want_dt64[..]), "TotalDowntime not an int64 duration");
    let mut back = SRMetric::default();
    assert!(back.unmarshal_msg(&b).unwrap().is_empty());
    assert_eq!((back.deployment_id.as_str(), back.online, back.replicated_size), ("dep", true, 11));
    assert_eq!(back.total_downtime, std::time::Duration::from_secs(3));
    assert_eq!(back.latency.curr, std::time::Duration::from_millis(5));
    assert_eq!(back.marshal_msg(Vec::new()).unwrap(), b);

    let mut sum = SRMetricsSummary::default();
    sum.replica_count = 4;
    sum.metrics.insert("dep".into(), m);
    let b = sum.marshal_msg(Vec::new()).unwrap();
    assert_eq!(&b[..1 + 14], &cat(&[&[0x87], &s("ActiveWorkers")])[..]);
    let mut back = SRMetricsSummary::default();
    assert!(back.unmarshal_msg(&b).unwrap().is_empty());
    assert_eq!(back.replica_count, 4);
    assert_eq!(back.metrics["dep"].endpoint, "http://x");

    let state = bare_sr_stats();
    state.replica_size.store(8, Ordering::SeqCst);
    state.replica_count.store(2, Ordering::SeqCst);
    state.status_by_deployment.write().insert("dep".into(), SRStatus::default());
    let b = state.marshal_msg(Vec::new()).unwrap();
    assert_eq!(&b[..1 + 12], &cat(&[&[0x83], &s("ReplicaSize")])[..]);
    let mut back = bare_sr_stats();
    assert!(back.unmarshal_msg(&b).unwrap().is_empty());
    assert_eq!(back.replica_size.load(Ordering::SeqCst), 8);
    assert_eq!(back.replica_count.load(Ordering::SeqCst), 2);
    assert!(back.status_by_deployment.read().contains_key("dep"));
}

#[test]
fn metrics_v2_types() {
    let d = MetricDescription { namespace: "minio".into(), subsystem: "s3".into(), name: "requests".into(), help: "h".into(), type_: "counterMetric".into() };
    let b = d.marshal_msg(Vec::new()).unwrap();
    assert_eq!(b, cat(&[&[0x85], &s("Namespace"), &s("minio"), &s("Subsystem"), &s("s3"), &s("Name"), &s("requests"), &s("Help"), &s("h"), &s("Type"), &s("counterMetric")]));
    let mut back = MetricDescription::default();
    assert!(back.unmarshal_msg(&b).unwrap().is_empty());
    assert_eq!(back, d);

    let mut v = MetricV2::default();
    v.description = d;
    v.value = 1.5;
    v.static_labels.insert("a".into(), "b".into());
    v.histogram.insert("le1".into(), 7);
    let b = v.marshal_msg(Vec::new()).unwrap();
    assert_eq!(&b[..1 + 12], &cat(&[&[0x86], &s("Description")])[..]);
    let mut back = MetricV2::default();
    assert!(back.unmarshal_msg(&b).unwrap().is_empty());
    assert_eq!((back.value, back.static_labels["a"].as_str(), back.histogram["le1"]), (1.5, "b", 7));

    let g = MetricsGroupV2 { cache_interval: std::time::Duration::from_secs(1), metrics_group_opts: MetricsGroupOpts { depend_global_object_api: true, bucket_only: true, ..Default::default() }, ..Default::default() };
    let b = g.marshal_msg(Vec::new()).unwrap();
    assert_eq!(&b[..1 + 14], &cat(&[&[0x82], &s("cacheInterval")])[..]);
    let mut back = MetricsGroupV2::default();
    assert!(back.unmarshal_msg(&b).unwrap().is_empty());
    assert_eq!(back.cache_interval, std::time::Duration::from_secs(1));
    assert!(back.metrics_group_opts.depend_global_object_api && back.metrics_group_opts.bucket_only && !back.metrics_group_opts.depend_global_kms);

    let mut n: MetricName = "x".into();
    let b = metric_name_marshal_msg(&n, Vec::new()).unwrap();
    assert_eq!(b, s("x"));
    assert!(metric_name_unmarshal_msg(&mut n, &s("hello")).unwrap().is_empty());
    assert_eq!(n, "hello");
}

#[test]
fn tier_config_mgr_uses_the_go_key() {
    let mgr = new_tier_config_mgr(own_state());
    let mut tc = s3lite_admin_types::TierConfig::default();
    tc.version = "v1".into();
    tc.type_ = s3lite_admin_types::TierType(1);
    tc.name = "WARM".into();
    tc.s3 = Some(s3lite_admin_types::TierS3 { name: "WARM".into(), endpoint: "https://s3.example".into(), bucket: "b".into(), prefix: "p".into(), ..Default::default() });
    mgr.tiers.write().insert("WARM".into(), tc);
    let b = mgr.marshal_msg(Vec::new()).unwrap();
    // map of 1, key "Tiers" (the previous stand-in wrote the json spelling "tiers")
    assert_eq!(&b[..7], &cat(&[&[0x81], &s("Tiers")])[..]);
    let other = new_tier_config_mgr(own_state());
    assert!(other.unmarshal_msg(&b).unwrap().is_empty());
    let tiers = other.tiers.read();
    let got = &tiers["WARM"];
    assert_eq!((got.version.as_str(), got.name.as_str(), got.type_.0), ("v1", "WARM", 1));
    assert_eq!(got.s3.as_ref().unwrap().endpoint, "https://s3.example");
    assert!(got.azure.is_none() && got.gcs.is_none() && got.srv.is_none());
    drop(tiers);
    // re-encoding the decoded manager is stable
    assert_eq!(other.marshal_msg(Vec::new()).unwrap(), b);

    // A Go writer that spells every key (no omitempty), including nil pointers, decodes the same
    let full = cat(&[
        &[0x81], &s("Tiers"), &[0x81], &s("COLD"),
        &[0x87], &s("Version"), &s("v1"), &s("Type"), &[0x02], &s("Name"), &s("COLD"),
        &s("S3"), &[0xc0], &s("Azure"), &[0x82], &s("Name"), &s("COLD"), &s("Bucket"), &s("c"),
        &s("GCS"), &[0xc0], &s("MinIO"), &[0xc0],
    ]);
    let m = new_tier_config_mgr(own_state());
    assert!(m.unmarshal_msg(&full).unwrap().is_empty());
    let tiers = m.tiers.read();
    assert_eq!(tiers["COLD"].type_.0, 2);
    assert!(tiers["COLD"].s3.is_none());
    assert_eq!(tiers["COLD"].azure.as_ref().unwrap().bucket, "c");
    drop(tiers);
    // truncated and hostile input: an error, never a panic
    for cut in 0..b.len() {
        let _ = new_tier_config_mgr(own_state()).unmarshal_msg(&b[..cut]);
    }
    assert!(new_tier_config_mgr(own_state()).unmarshal_msg(&cat(&[&[0x81], &s("Tiers"), &[0xdf, 0xff, 0xff, 0xff, 0xff]])).is_err());
}

#[test]
fn legacy_usage_cache_entries_are_tuples() {
    // dataUsageEntryV2: array(4) {Size int64, Objects uint64, ObjSizes [dataUsageBucketLen]uint64, Children array of str}
    let mut b = vec![0x94, 0x0a, 0x03];
    let n = SizeHistogram::default().0.len();
    b.push(0xdc);
    b.extend_from_slice(&(n as u16).to_be_bytes());
    b.extend(std::iter::repeat_n(0u8, n));
    b.extend_from_slice(&[0x91]);
    b.extend_from_slice(&s("child"));
    let mut e = DataUsageEntryV2::default();
    assert!(e.unmarshal_msg(&b).unwrap().is_empty());
    assert_eq!((e.size, e.objects), (10, 3));
    assert!(e.children.contains("child"));
    // the same bytes as a V4 entry (Children first) are a type error, not a panic
    assert!(DataUsageEntryV4::default().unmarshal_msg(&b).is_err());
}

// ---- byte-safe strings ----

#[test]
fn go_string_bytes_roundtrip_for_any_bytes() {
    // deterministic pseudo random inputs, biased towards high bytes and the escape marker bytes (EF B7 90)
    let mut x: u64 = 0x9e3779b97f4a7c15;
    let mut next = || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x
    };
    for i in 0..20000 {
        let len = (next() % 24) as usize;
        let mut v: Vec<u8> = (0..len)
            .map(|_| match next() % 6 {
                0 => 0xef,
                1 => 0xb7,
                2 => 0x90,
                3 => (next() % 256) as u8,
                4 => 0x80 | (next() % 64) as u8,
                _ => b'a' + (next() % 26) as u8,
            })
            .collect();
        if i % 7 == 0 {
            v.extend_from_slice("héllo €".as_bytes());
        }
        let state = msgp::go_string_from_bytes(&v);
        assert_eq!(&msgp::go_string_to_bytes(&state)[..], &v[..], "round trip of {v:02x?}");
        // and through the msgp string encoding
        let enc = msgp::append_string_from_bytes(Vec::new(), &v);
        let (dec, rest) = msgp::read_string_bytes(&enc).unwrap();
        assert!(rest.is_empty());
        assert_eq!(dec, state);
        assert_eq!(msgp::append_string(Vec::new(), &dec), enc, "re-encoded bytes differ for {v:02x?}");
    }
    // valid UTF-8 without the marker is untouched
    assert_eq!(msgp::go_string_from_bytes("plain é€".as_bytes()), "plain é€");
}

#[test]
fn non_utf8_user_metadata_survives_xl_meta() {
    // xl.meta written by Go with a MetaUser value that is not UTF-8 (a Go string holds any bytes)
    let raw: &[u8] = &[b'a', 0xff, 0xfe, b'z', 0xc3];
    let mut o = XlMetaV2Object::default();
    o.meta_user.insert("x-amz-meta-bin".to_string(), msgp::go_string_from_bytes(raw));
    let mut v = XlMetaV2Version::default();
    v.type_ = OBJECT_TYPE;
    v.object_v2 = Some(Box::new(o));
    let b = v.marshal_msg(Vec::new()).unwrap();
    // the bytes of the value are on the wire untouched: str(5) a ff fe z c3
    let needle = [0xa5, b'a', 0xff, 0xfe, b'z', 0xc3];
    assert!(b.windows(needle.len()).any(|w| w == needle), "the raw bytes are not on the wire");
    let mut back = XlMetaV2Version::default();
    assert!(back.unmarshal_msg(&b).unwrap().is_empty());
    assert_eq!(back.marshal_msg(Vec::new()).unwrap(), b);
    let file_info = back.to_file_info("bucket", "obj", true);
    if let Ok(file_info) = file_info {
        assert_eq!(&msgp::go_string_to_bytes(&file_info.metadata["x-amz-meta-bin"])[..], raw);
    }
    // the signature hashes the Go bytes, not the escaped spelling
    let h1 = back.header();
    let mut other = XlMetaV2Version::default();
    other.unmarshal_msg(&b).unwrap();
    assert_eq!(other.header().signature, h1.signature);
}

// ---- Go zero time in JSON and in formatted text ----

#[derive(serde::Serialize, serde::Deserialize, Default, PartialEq, Debug)]
struct GoTimeField {
    #[serde(with = "s3lite_time::go_json")]
    t: Timestamp,
}

#[test]
fn unset_time_reads_like_go_zero_time() {
    use chrono::TimeZone;
    // JSON: an unset value is Go's zero time, year 1, and year 1 reads back as unset
    assert_eq!(serde_json::to_string(&GoTimeField::default()).unwrap(), r#"{"t":"0001-01-01T00:00:00Z"}"#);
    let back: GoTimeField = serde_json::from_str(r#"{"t":"0001-01-01T00:00:00Z"}"#).unwrap();
    assert_eq!(back, GoTimeField::default());
    // a real time uses Go's RFC3339Nano spelling (no trailing zeros of the fraction)
    let w = GoTimeField { t: chrono::Utc.timestamp_opt(1_700_000_000, 120_000_000).unwrap().into() };
    assert_eq!(serde_json::to_string(&w).unwrap(), r#"{"t":"2023-11-14T22:13:20.12Z"}"#);
    let w = GoTimeField { t: chrono::Utc.timestamp_opt(1_700_000_000, 0).unwrap().into() };
    assert_eq!(serde_json::to_string(&w).unwrap(), r#"{"t":"2023-11-14T22:13:20Z"}"#);
    // only year 1 is zero: the unix epoch (Go's timeSentinel) and the 1970 sentinel of xl.meta v0 are real times
    assert!(msgp::time_is_go_zero(&Timestamp::default()));
    assert!(msgp::time_is_go_zero(&msgp::go_zero_time()));
    assert!(!msgp::time_is_go_zero(&Timestamp::epoch()));
    assert!(!msgp::time_is_go_zero(&chrono::Utc.timestamp_opt(0, 1).unwrap().into()));
}
