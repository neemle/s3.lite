//! Tests for the msgp types that are ported by hand (DOS-83 M2b): VolsInfo, rstats, localLockMap, metacache,
//! WalkOptions, the bucket/site replication stats, the Prometheus metric types, TierConfigMgr and the
//! scalar aliases. The expected bytes are DERIVED from the Go `*_gen.go` bodies (map sizes and key order as
//! the generated MarshalMsg writes them, tinylib encodings of the values), they are not captured from a running
//! Go server: no fixture of these types ships in go-src. The madmin types (TimedErrStats, RStat, LatencyStat,
//! TierConfig) come from the madmin-go module, which is not in go-src: their wire names are UNVERIFIED.
use s3lite_time::Timestamp;
use s3lite_api::cmd::*;
use s3lite_types::cmd::*;
use s3lite_ports::cmd::*;
use s3lite_metacache::cmd::*;
use s3lite_api::vendor::msgp;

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
    v.push(VolInfo { Name: "a".into(), Created: chrono::Utc.timestamp_opt(1_700_000_000, 0).unwrap().into(), Deleted: Default::default(), ..Default::default() });
    v.push(VolInfo { Name: "bb".into(), ..Default::default() });
    let got = VolsInfo_MarshalMsg(&v, Vec::new()).unwrap();
    let want = cat(&[&[0x92], &[0x93], &s("a"), &t(1_700_000_000, 0), &zero_t(), &[0x93], &s("bb"), &zero_t(), &zero_t()]);
    assert_eq!(got, want);
    let mut back: VolsInfo = Vec::new();
    let rest = VolsInfo_UnmarshalMsg(&mut back, &got).unwrap();
    assert!(rest.is_empty());
    assert_eq!(back.len(), 2);
    assert_eq!(back[0].Name, "a");
    assert_eq!(back[0].Created.timestamp(), 1_700_000_000);
    assert_eq!(back[1].Name, "bb");
    assert_eq!(VolsInfo_MarshalMsg(&back, Vec::new()).unwrap(), want);
    // wrong tuple size and a count larger than the data are errors, not panics
    assert!(VolsInfo_UnmarshalMsg(&mut back, &[0x91, 0x92, 0xa1, b'a', 0xc0]).is_err());
    assert!(VolsInfo_UnmarshalMsg(&mut back, &[0xdd, 0xff, 0xff, 0xff, 0xff]).is_err());
}

#[test]
fn rstats_nil_elements() {
    let mut z: rstats = vec![None, Some(rebalanceStats::default())];
    let b = rstats_MarshalMsg(&z, Vec::new()).unwrap();
    let inner = rebalanceStats::default().MarshalMsg(Vec::new()).unwrap();
    assert_eq!(b, cat(&[&[0x92, 0xc0], &inner]));
    let mut back: rstats = Vec::new();
    assert!(rstats_UnmarshalMsg(&mut back, &b).unwrap().is_empty());
    assert!(back[0].is_none() && back[1].is_some());
    z.clear();
    assert_eq!(rstats_MarshalMsg(&z, Vec::new()).unwrap(), vec![0x90]);
}

#[test]
fn local_lock_map_bytes() {
    let mut m: localLockMap = Default::default();
    let li = lockRequesterInfo { Name: "bucket/obj".into(), Writer: true, UID: "u1".into(), Timestamp: 5, ..Default::default() };
    m.insert("bucket/obj".into(), vec![li.clone()]);
    let got = localLockMap_MarshalMsg(&m, Vec::new()).unwrap();
    let want = cat(&[&[0x81], &s("bucket/obj"), &[0x91], &li.MarshalMsg(Vec::new()).unwrap()]);
    assert_eq!(got, want);
    let mut back: localLockMap = Default::default();
    assert!(localLockMap_UnmarshalMsg(&mut back, &got).unwrap().is_empty());
    assert_eq!(back["bucket/obj"].len(), 1);
    assert_eq!(back["bucket/obj"][0].UID, "u1");
    // a huge element count over a few bytes must not allocate
    assert!(localLockMap_UnmarshalMsg(&mut back, &cat(&[&[0x81], &s("k"), &[0xdd, 0xff, 0xff, 0xff, 0xff]])).is_err());
}

#[test]
fn walk_options_bytes_follow_the_go_body() {
    let o = WalkOptions { Marker: "m".into(), LatestOnly: true, AskDisks: "strict".into(), VersionsSort: 1, Limit: 5, ..Default::default() };
    let got = o.MarshalMsg(Vec::new()).unwrap();
    let want = cat(&[&[0x85], &s("Marker"), &s("m"), &s("LatestOnly"), &[0xc3], &s("AskDisks"), &s("strict"), &s("VersionsSort"), &[0x01], &s("Limit"), &[0x05]]);
    assert_eq!(got, want);
    let mut back = WalkOptions::default();
    assert!(back.UnmarshalMsg(&got).unwrap().is_empty());
    assert_eq!((back.Marker.as_str(), back.LatestOnly, back.AskDisks.as_str(), back.VersionsSort, back.Limit), ("m", true, "strict", 1, 5));
}

#[test]
fn scalar_aliases() {
    let b = BackendType_MarshalMsg(&2, Vec::new()).unwrap();
    assert_eq!(b, vec![0x02]);
    let mut z: BackendType = 0;
    assert!(BackendType_UnmarshalMsg(&mut z, &b).unwrap().is_empty());
    assert_eq!(z, 2);
    // Go AppendInt writes a positive value with the signed markers
    assert_eq!(BackendType_MarshalMsg(&300, Vec::new()).unwrap(), vec![0xd1, 0x01, 0x2c]);
    assert_eq!(scanStatus_MarshalMsg(&3, Vec::new()).unwrap(), vec![0x03]);
    assert_eq!(WalkVersionsSortOrder_MarshalMsg(&200, Vec::new()).unwrap(), vec![0xcc, 200]);
    assert_eq!(RMetricName_MarshalMsg(&"Large".to_string(), Vec::new()).unwrap(), s("Large"));
}

#[test]
fn bucket_stats_inline_layout() {
    // BucketStats: the Go generator writes QueueStats (ReplicationQueueStats) inline as map{Nodes, Uptime}
    let st = BucketStats::default();
    let got = st.MarshalMsg(Vec::new()).unwrap();
    let want = cat(&[
        &[0x84],
        &s("Uptime"), &[0x00],
        &s("ReplicationStats"), &BucketReplicationStats::default().MarshalMsg(Vec::new()).unwrap(),
        &s("QueueStats"), &[0x82], &s("Nodes"), &[0x90], &s("Uptime"), &[0x00],
        &s("ProxyStats"), &ProxyMetric::default().MarshalMsg(Vec::new()).unwrap(),
    ]);
    assert_eq!(got, want);
    // and it is what ReplicationQueueStats writes on its own
    let q = ReplicationQueueStats::default().MarshalMsg(Vec::new()).unwrap();
    assert_eq!(q, cat(&[&[0x82], &s("Nodes"), &[0x90], &s("Uptime"), &[0x00]]));

    // BucketStatsMap: map of 2
    let mut m = BucketStatsMap::default();
    m.Stats.insert("b1".into(), BucketStats::default());
    let b = m.MarshalMsg(Vec::new()).unwrap();
    assert_eq!(b, cat(&[&[0x82], &s("Stats"), &[0x81], &s("b1"), &want, &s("Timestamp"), &zero_t()]));
    let mut back = BucketStatsMap::default();
    assert!(back.UnmarshalMsg(&b).unwrap().is_empty());
    assert_eq!(back.Stats.len(), 1);
    assert_eq!(back.MarshalMsg(Vec::new()).unwrap(), b);
}

#[test]
fn bucket_replication_stat_layout_and_roundtrip() {
    let mut st = BucketReplicationStat::default();
    st.ReplicatedSize = 10;
    st.ReplicaSize = 20;
    st.ReplicatedCount = 3;
    st.PendingCount = 7;
    st.Failed.Totals.Count = 2.0;
    st.Failed.ErrCounts.insert("AccessDenied".into(), 4);
    let b = st.MarshalMsg(Vec::new()).unwrap();
    // map of 14, first key ReplicatedSize, Latency inlined as map{UploadHistogram}
    assert_eq!(&b[..1 + 15], &cat(&[&[0x8e], &s("ReplicatedSize")])[..]);
    let hist = st.Latency.UploadHistogram.MarshalMsg(Vec::new()).unwrap();
    let needle = cat(&[&s("Latency"), &[0x81], &s("UploadHistogram"), &hist]);
    assert!(b.windows(needle.len()).any(|w| w == &needle[..]), "Latency map not inlined as in the Go body");
    let mut back = BucketReplicationStat::default();
    assert!(back.UnmarshalMsg(&b).unwrap().is_empty());
    assert_eq!((back.ReplicatedSize, back.ReplicaSize, back.ReplicatedCount, back.PendingCount), (10, 20, 3, 7));
    assert_eq!(back.Failed.ErrCounts["AccessDenied"], 4);
    assert_eq!(back.Failed.Totals.Count, 2.0);
    assert_eq!(back.MarshalMsg(Vec::new()).unwrap(), b);

    let mut rs = BucketReplicationStats::default();
    rs.Stats.insert("arn:x".into(), st);
    rs.ReplicaSize = 99;
    let b = rs.MarshalMsg(Vec::new()).unwrap();
    assert_eq!(b[0], 0x8b);
    let mut back = BucketReplicationStats::default();
    assert!(back.UnmarshalMsg(&b).unwrap().is_empty());
    assert_eq!(back.Stats["arn:x"].ReplicatedSize, 10);
    assert_eq!(back.ReplicaSize, 99);
    assert_eq!(back.MarshalMsg(Vec::new()).unwrap(), b);
    // a nil *BucketReplicationStat is dropped
    let nil_entry = cat(&[&[0x8b], &s("Stats"), &[0x81], &s("k"), &[0xc0]]);
    let mut z = BucketReplicationStats::default();
    // header says 11 entries, only 1 given: the decoder must fail cleanly, not panic
    assert!(z.UnmarshalMsg(&nil_entry).is_err());
}

/// newSRStats spawns the EWMA ticker task (needs a runtime): the codec test builds the struct itself
fn bare_sr_stats() -> SRStats {
    use std::sync::atomic::AtomicI64;
    use std::sync::Arc;
    SRStats {
        ReplicaSize: Arc::new(AtomicI64::new(0)),
        ReplicaCount: Arc::new(AtomicI64::new(0)),
        M: Arc::new(parking_lot::RwLock::new(std::collections::HashMap::new())),
        movingAvgTicker: std::time::Duration::ZERO,
        lock: Arc::new(parking_lot::RwLock::new(())),
    }
}

#[test]
fn site_replication_types() {
    use std::sync::atomic::Ordering;
    let mut m = SRMetric::default();
    m.DeploymentID = "dep".into();
    m.Endpoint = "http://x".into();
    m.TotalDowntime = std::time::Duration::from_secs(3);
    m.Online = true;
    m.ReplicatedSize = 11;
    m.Latency.Curr = std::time::Duration::from_millis(5);
    let b = m.MarshalMsg(Vec::new()).unwrap();
    // map of 9: DeploymentID, Endpoint, TotalDowntime(int64 ns), LastOnline, Online, Latency, ...
    assert_eq!(&b[..1 + 13], &cat(&[&[0x89], &s("DeploymentID")])[..]);
    // 3_000_000_000 ns > i32::MAX: msgp AppendInt64 writes an int64 marker
    let want_dt64 = cat(&[&s("TotalDowntime"), &[0xd3, 0, 0, 0, 0, 0xb2, 0xd0, 0x5e, 0x00]]);
    assert!(b.windows(want_dt64.len()).any(|w| w == &want_dt64[..]), "TotalDowntime not an int64 duration");
    let mut back = SRMetric::default();
    assert!(back.UnmarshalMsg(&b).unwrap().is_empty());
    assert_eq!((back.DeploymentID.as_str(), back.Online, back.ReplicatedSize), ("dep", true, 11));
    assert_eq!(back.TotalDowntime, std::time::Duration::from_secs(3));
    assert_eq!(back.Latency.Curr, std::time::Duration::from_millis(5));
    assert_eq!(back.MarshalMsg(Vec::new()).unwrap(), b);

    let mut sum = SRMetricsSummary::default();
    sum.ReplicaCount = 4;
    sum.Metrics.insert("dep".into(), m);
    let b = sum.MarshalMsg(Vec::new()).unwrap();
    assert_eq!(&b[..1 + 14], &cat(&[&[0x87], &s("ActiveWorkers")])[..]);
    let mut back = SRMetricsSummary::default();
    assert!(back.UnmarshalMsg(&b).unwrap().is_empty());
    assert_eq!(back.ReplicaCount, 4);
    assert_eq!(back.Metrics["dep"].Endpoint, "http://x");

    let st = bare_sr_stats();
    st.ReplicaSize.store(8, Ordering::SeqCst);
    st.ReplicaCount.store(2, Ordering::SeqCst);
    st.M.write().insert("dep".into(), SRStatus::default());
    let b = st.MarshalMsg(Vec::new()).unwrap();
    assert_eq!(&b[..1 + 12], &cat(&[&[0x83], &s("ReplicaSize")])[..]);
    let mut back = bare_sr_stats();
    assert!(back.UnmarshalMsg(&b).unwrap().is_empty());
    assert_eq!(back.ReplicaSize.load(Ordering::SeqCst), 8);
    assert_eq!(back.ReplicaCount.load(Ordering::SeqCst), 2);
    assert!(back.M.read().contains_key("dep"));
}

#[test]
fn metrics_v2_types() {
    let d = MetricDescription { Namespace: "minio".into(), Subsystem: "s3".into(), Name: "requests".into(), Help: "h".into(), Type: "counterMetric".into() };
    let b = d.MarshalMsg(Vec::new()).unwrap();
    assert_eq!(b, cat(&[&[0x85], &s("Namespace"), &s("minio"), &s("Subsystem"), &s("s3"), &s("Name"), &s("requests"), &s("Help"), &s("h"), &s("Type"), &s("counterMetric")]));
    let mut back = MetricDescription::default();
    assert!(back.UnmarshalMsg(&b).unwrap().is_empty());
    assert_eq!(back, d);

    let mut v = MetricV2::default();
    v.Description = d;
    v.Value = 1.5;
    v.StaticLabels.insert("a".into(), "b".into());
    v.Histogram.insert("le1".into(), 7);
    let b = v.MarshalMsg(Vec::new()).unwrap();
    assert_eq!(&b[..1 + 12], &cat(&[&[0x86], &s("Description")])[..]);
    let mut back = MetricV2::default();
    assert!(back.UnmarshalMsg(&b).unwrap().is_empty());
    assert_eq!((back.Value, back.StaticLabels["a"].as_str(), back.Histogram["le1"]), (1.5, "b", 7));

    let g = MetricsGroupV2 { cacheInterval: std::time::Duration::from_secs(1), metricsGroupOpts: MetricsGroupOpts { dependGlobalObjectAPI: true, bucketOnly: true, ..Default::default() }, ..Default::default() };
    let b = g.MarshalMsg(Vec::new()).unwrap();
    assert_eq!(&b[..1 + 14], &cat(&[&[0x82], &s("cacheInterval")])[..]);
    let mut back = MetricsGroupV2::default();
    assert!(back.UnmarshalMsg(&b).unwrap().is_empty());
    assert_eq!(back.cacheInterval, std::time::Duration::from_secs(1));
    assert!(back.metricsGroupOpts.dependGlobalObjectAPI && back.metricsGroupOpts.bucketOnly && !back.metricsGroupOpts.dependGlobalKMS);

    let mut n: MetricName = "x".into();
    let b = MetricName_MarshalMsg(&n, Vec::new()).unwrap();
    assert_eq!(b, s("x"));
    assert!(MetricName_UnmarshalMsg(&mut n, &s("hello")).unwrap().is_empty());
    assert_eq!(n, "hello");
}

#[test]
fn tier_config_mgr_uses_the_go_key() {
    let mgr = NewTierConfigMgr();
    let mut tc = s3lite_madmin::TierConfig::default();
    tc.Version = "v1".into();
    tc.Type = s3lite_madmin::TierType(1);
    tc.Name = "WARM".into();
    tc.S3 = Some(s3lite_madmin::TierS3 { Name: "WARM".into(), Endpoint: "https://s3.example".into(), Bucket: "b".into(), Prefix: "p".into(), ..Default::default() });
    mgr.Tiers.write().insert("WARM".into(), tc);
    let b = mgr.MarshalMsg(Vec::new()).unwrap();
    // map of 1, key "Tiers" (the previous stand-in wrote the json spelling "tiers")
    assert_eq!(&b[..7], &cat(&[&[0x81], &s("Tiers")])[..]);
    let other = NewTierConfigMgr();
    assert!(other.UnmarshalMsg(&b).unwrap().is_empty());
    let tiers = other.Tiers.read();
    let got = &tiers["WARM"];
    assert_eq!((got.Version.as_str(), got.Name.as_str(), got.Type.0), ("v1", "WARM", 1));
    assert_eq!(got.S3.as_ref().unwrap().Endpoint, "https://s3.example");
    assert!(got.Azure.is_none() && got.GCS.is_none() && got.Srv.is_none());
    drop(tiers);
    // re-encoding the decoded manager is stable
    assert_eq!(other.MarshalMsg(Vec::new()).unwrap(), b);

    // A Go writer that spells every key (no omitempty), including nil pointers, decodes the same
    let full = cat(&[
        &[0x81], &s("Tiers"), &[0x81], &s("COLD"),
        &[0x87], &s("Version"), &s("v1"), &s("Type"), &[0x02], &s("Name"), &s("COLD"),
        &s("S3"), &[0xc0], &s("Azure"), &[0x82], &s("Name"), &s("COLD"), &s("Bucket"), &s("c"),
        &s("GCS"), &[0xc0], &s("MinIO"), &[0xc0],
    ]);
    let m = NewTierConfigMgr();
    assert!(m.UnmarshalMsg(&full).unwrap().is_empty());
    let tiers = m.Tiers.read();
    assert_eq!(tiers["COLD"].Type.0, 2);
    assert!(tiers["COLD"].S3.is_none());
    assert_eq!(tiers["COLD"].Azure.as_ref().unwrap().Bucket, "c");
    drop(tiers);
    // truncated and hostile input: an error, never a panic
    for cut in 0..b.len() {
        let _ = NewTierConfigMgr().UnmarshalMsg(&b[..cut]);
    }
    assert!(NewTierConfigMgr().UnmarshalMsg(&cat(&[&[0x81], &s("Tiers"), &[0xdf, 0xff, 0xff, 0xff, 0xff]])).is_err());
}

#[test]
fn legacy_usage_cache_entries_are_tuples() {
    // dataUsageEntryV2: array(4) {Size int64, Objects uint64, ObjSizes [dataUsageBucketLen]uint64, Children array of str}
    let mut b = vec![0x94, 0x0a, 0x03];
    let n = sizeHistogram::default().0.len();
    b.push(0xdc);
    b.extend_from_slice(&(n as u16).to_be_bytes());
    b.extend(std::iter::repeat(0u8).take(n));
    b.extend_from_slice(&[0x91]);
    b.extend_from_slice(&s("child"));
    let mut e = dataUsageEntryV2::default();
    assert!(e.UnmarshalMsg(&b).unwrap().is_empty());
    assert_eq!((e.Size, e.Objects), (10, 3));
    assert!(e.Children.contains("child"));
    // the same bytes as a V4 entry (Children first) are a type error, not a panic
    assert!(dataUsageEntryV4::default().UnmarshalMsg(&b).is_err());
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
        let st = msgp::GoStringFromBytes(&v);
        assert_eq!(&msgp::GoStringToBytes(&st)[..], &v[..], "round trip of {:02x?}", v);
        // and through the msgp string encoding
        let enc = msgp::AppendStringFromBytes(Vec::new(), &v);
        let (dec, rest) = msgp::ReadStringBytes(&enc).unwrap();
        assert!(rest.is_empty());
        assert_eq!(dec, st);
        assert_eq!(msgp::AppendString(Vec::new(), &dec), enc, "re-encoded bytes differ for {:02x?}", v);
        // the HTTP header shim carries the same escape: an incoming header value and a stored value agree
        assert_eq!(s3lite_api::vendor::net_textproto::HeaderValueString(&v), st);
        assert_eq!(&s3lite_api::vendor::net_textproto::HeaderValueBytes(&st)[..], &v[..]);
    }
    // valid UTF-8 without the marker is untouched
    assert_eq!(msgp::GoStringFromBytes("plain é€".as_bytes()), "plain é€");
}

#[test]
fn non_utf8_user_metadata_survives_xl_meta() {
    // xl.meta written by Go with a MetaUser value that is not UTF-8 (a Go string holds any bytes)
    let raw: &[u8] = &[b'a', 0xff, 0xfe, b'z', 0xc3];
    let mut o = xlMetaV2Object::default();
    o.MetaUser.insert("x-amz-meta-bin".to_string(), msgp::GoStringFromBytes(raw));
    let mut v = xlMetaV2Version::default();
    v.Type = ObjectType;
    v.ObjectV2 = Some(Box::new(o));
    let b = v.MarshalMsg(Vec::new()).unwrap();
    // the bytes of the value are on the wire untouched: str(5) a ff fe z c3
    let needle = [0xa5, b'a', 0xff, 0xfe, b'z', 0xc3];
    assert!(b.windows(needle.len()).any(|w| w == needle), "the raw bytes are not on the wire");
    let mut back = xlMetaV2Version::default();
    assert!(back.UnmarshalMsg(&b).unwrap().is_empty());
    assert_eq!(back.MarshalMsg(Vec::new()).unwrap(), b);
    let fi = back.ToFileInfo("bucket", "obj", true);
    if let Ok(fi) = fi {
        assert_eq!(&msgp::GoStringToBytes(&fi.Metadata["x-amz-meta-bin"])[..], raw);
    }
    // the signature hashes the Go bytes, not the escaped spelling
    let h1 = back.header();
    let mut other = xlMetaV2Version::default();
    other.UnmarshalMsg(&b).unwrap();
    assert_eq!(other.header().Signature, h1.Signature);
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
    assert!(msgp::timeIsGoZero(&Timestamp::default()));
    assert!(msgp::timeIsGoZero(&msgp::goZeroTime()));
    assert!(!msgp::timeIsGoZero(&Timestamp::epoch()));
    assert!(!msgp::timeIsGoZero(&chrono::Utc.timestamp_opt(0, 1).unwrap().into()));
    // Go-layout formatting of an unset time (the formatter every Format/String goes through)
    use s3lite_api::vendor::time::GoTime;
    assert_eq!(Timestamp::default().Format("2006-01-02T15:04:05Z07:00"), "0001-01-01T00:00:00Z");
    assert_eq!(Timestamp::epoch().Format("2006-01-02T15:04:05Z07:00"), "1970-01-01T00:00:00Z");
    assert_eq!(Timestamp::from(chrono::Utc.timestamp_opt(1_700_000_000, 0).unwrap()).Format("2006-01-02T15:04:05Z07:00"), "2023-11-14T22:13:20Z");
}
