//! MessagePack codecs of the tier configuration and the site replication statistics (used by the bucket metadata and
//! the replication metrics files): round trips, tolerant readers, truncated input.
use s3lite_gostd::vendor::msgp;
use s3lite_madmin::*;
use std::time::Duration;

fn truncations(packed: &[u8]) -> Vec<&[u8]> {
    (0..packed.len()).step_by(3.max(packed.len() / 40)).map(|n| &packed[..n]).collect()
}

#[test]
fn replication_statistics_round_trip() {
    let r = RStat { Count: 2.5, Bytes: 4096 };
    let mut back = RStat::default();
    assert!(back.UnmarshalMsg(&r.MarshalMsg(Vec::new()).unwrap()).unwrap().is_empty());
    assert_eq!(back, r);

    let t = TimedErrStats {
        LastMinute: RStat { Count: 1.0, Bytes: 10 },
        LastHour: RStat { Count: 2.0, Bytes: 20 },
        Totals: RStat { Count: 3.0, Bytes: 30 },
        ErrCounts: [("timeout".to_string(), 3), ("eof".to_string(), 1)].into_iter().collect(),
    };
    let packed = t.MarshalMsg(Vec::new()).unwrap();
    let mut back = TimedErrStats::default();
    assert!(back.UnmarshalMsg(&packed).unwrap().is_empty());
    assert_eq!(back, t);

    let l = LatencyStat { Curr: Duration::from_millis(5), Avg: Duration::from_millis(6), Max: Duration::from_secs(1) };
    let mut back = LatencyStat::default();
    assert!(back.UnmarshalMsg(&l.MarshalMsg(Vec::new()).unwrap()).unwrap().is_empty());
    assert_eq!(back, l);
}

#[test]
fn statistics_readers_accept_the_json_spelling_and_skip_unknown_keys() {
    let mut o = msgp::AppendMapHeader(Vec::new(), 3);
    o = msgp::AppendString(o, "count");
    o = msgp::AppendFloat64(o, 7.0);
    o = msgp::AppendString(o, "unknown");
    o = msgp::AppendString(o, "ignored");
    o = msgp::AppendString(o, "bytes");
    o = msgp::AppendInt64(o, 9);
    let mut r = RStat::default();
    assert!(r.UnmarshalMsg(&o).unwrap().is_empty());
    assert_eq!(r, RStat { Count: 7.0, Bytes: 9 });

    let mut o = msgp::AppendMapHeader(Vec::new(), 5);
    for (k, c) in [("lastMinute", 1.0), ("lastHour", 2.0), ("totals", 3.0)] {
        o = msgp::AppendString(o, k);
        o = RStat { Count: c, Bytes: 0 }.MarshalMsg(o).unwrap();
    }
    o = msgp::AppendString(o, "errCounts");
    o = msgp::AppendNil(o);
    o = msgp::AppendString(o, "extra");
    o = msgp::AppendBool(o, true);
    let mut t = TimedErrStats::default();
    t.ErrCounts.insert("stale".into(), 1);
    assert!(t.UnmarshalMsg(&o).unwrap().is_empty());
    assert_eq!((t.LastMinute.Count, t.LastHour.Count, t.Totals.Count), (1.0, 2.0, 3.0));
    assert!(t.ErrCounts.is_empty(), "a nil map decodes as the empty one");

    let mut o = msgp::AppendMapHeader(Vec::new(), 4);
    for (k, ns) in [("curr", 1i64), ("avg", 2), ("max", -5)] {
        o = msgp::AppendString(o, k);
        o = msgp::AppendDuration(o, ns);
    }
    o = msgp::AppendString(o, "other");
    o = msgp::AppendInt(o, 1);
    let mut l = LatencyStat::default();
    assert!(l.UnmarshalMsg(&o).unwrap().is_empty());
    assert_eq!((l.Curr, l.Avg, l.Max), (Duration::from_nanos(1), Duration::from_nanos(2), Duration::ZERO));
}

#[test]
fn truncated_or_mistyped_statistics_are_errors() {
    let t = TimedErrStats { ErrCounts: [("e".to_string(), 1)].into_iter().collect(), ..Default::default() };
    let packed = t.MarshalMsg(Vec::new()).unwrap();
    for cut in truncations(&packed) {
        assert!(TimedErrStats::default().UnmarshalMsg(cut).is_err(), "{} bytes", cut.len());
    }
    assert!(RStat::default().UnmarshalMsg(&[0x01]).is_err());
    assert!(LatencyStat::default().UnmarshalMsg(&[0x01]).is_err());
    let mut o = msgp::AppendMapHeader(Vec::new(), 1);
    o = msgp::AppendString(o, "ErrCounts");
    o = msgp::AppendString(o, "not a map");
    assert!(TimedErrStats::default().UnmarshalMsg(&o).is_err());
    let mut o = msgp::AppendMapHeader(Vec::new(), 1);
    o = msgp::AppendString(o, "ErrCounts");
    o = msgp::AppendMapHeader(o, 1);
    o = msgp::AppendString(o, "k");
    o = msgp::AppendString(o, "v");
    assert!(TimedErrStats::default().UnmarshalMsg(&o).is_err());
}

fn s3() -> TierS3 {
    TierS3 {
        Endpoint: "e".into(),
        AccessKey: "ak".into(),
        SecretKey: "sk".into(),
        Bucket: "b".into(),
        Prefix: "p".into(),
        Region: "r".into(),
        StorageClass: "sc".into(),
        AWSRole: true,
        AWSRoleWebIdentityTokenFile: "f".into(),
        AWSRoleARN: "arn".into(),
        AWSRoleSessionName: "sn".into(),
        AWSRoleDurationSeconds: 900,
        ..Default::default()
    }
}

#[test]
fn tier_sections_round_trip_through_msgp() {
    let sp = ServicePrincipalAuth { TenantID: "t".into(), ClientID: "c".into(), ClientSecret: "s".into() };
    let mut back = ServicePrincipalAuth::default();
    assert!(back.UnmarshalMsg(&sp.MarshalMsg(Vec::new()).unwrap()).unwrap().is_empty());
    assert_eq!(back, sp);

    let s3 = s3();
    let mut back = TierS3::default();
    assert!(back.UnmarshalMsg(&s3.MarshalMsg(Vec::new()).unwrap()).unwrap().is_empty());
    assert_eq!(back, s3);

    let az = TierAzure { Endpoint: "e".into(), AccountName: "n".into(), AccountKey: "k".into(), Bucket: "b".into(), Prefix: "p".into(), Region: "r".into(), StorageClass: "sc".into(), SPAuth: sp, ..Default::default() };
    let mut back = TierAzure::default();
    assert!(back.UnmarshalMsg(&az.MarshalMsg(Vec::new()).unwrap()).unwrap().is_empty());
    assert_eq!(back, az);

    let gcs = TierGCS { Endpoint: "e".into(), Creds: "c".into(), Bucket: "b".into(), Prefix: "p".into(), Region: "r".into(), StorageClass: "sc".into(), ..Default::default() };
    let mut back = TierGCS::default();
    assert!(back.UnmarshalMsg(&gcs.MarshalMsg(Vec::new()).unwrap()).unwrap().is_empty());
    assert_eq!(back, gcs);

    let srv = TierSrv { Endpoint: "e".into(), AccessKey: "a".into(), SecretKey: "s".into(), Bucket: "b".into(), Prefix: "p".into(), Region: "r".into(), ..Default::default() };
    let mut back = TierSrv::default();
    assert!(back.UnmarshalMsg(&srv.MarshalMsg(Vec::new()).unwrap()).unwrap().is_empty());
    assert_eq!(back, srv);
}

#[test]
fn tier_configs_keep_their_active_section_and_type() {
    let mut c = TierConfig { Version: TierConfigVer.into(), Type: S3, Name: "WARM".into(), S3: Some(s3()), ..Default::default() };
    c.Srv = Some(TierSrv { Bucket: "sb".into(), ..Default::default() });
    c.Azure = Some(TierAzure { Bucket: "ab".into(), ..Default::default() });
    c.GCS = Some(TierGCS { Bucket: "gb".into(), ..Default::default() });
    let packed = c.MarshalMsg(Vec::new()).unwrap();
    let mut back = TierConfig { Name: "stale".into(), ..Default::default() };
    assert!(back.UnmarshalMsg(&packed).unwrap().is_empty());
    assert_eq!((back.Version.as_str(), back.Type, back.Name.as_str()), (TierConfigVer, S3, "WARM"));
    assert_eq!(back.S3, c.S3);
    assert_eq!((back.Azure.unwrap().Bucket, back.GCS.unwrap().Bucket, back.Srv.unwrap().Bucket), ("ab".to_string(), "gb".to_string(), "sb".to_string()));

    // absent sections are nil on the wire and stay None
    let bare = TierConfig { Version: TierConfigVer.into(), Type: Unsupported, ..Default::default() };
    let mut back = TierConfig::default();
    assert!(back.UnmarshalMsg(&bare.MarshalMsg(Vec::new()).unwrap()).unwrap().is_empty());
    assert!(back.S3.is_none() && back.Azure.is_none() && back.GCS.is_none() && back.Srv.is_none());
}

#[test]
fn tier_readers_skip_unknown_keys_and_reject_damage() {
    let mut o = msgp::AppendMapHeader(Vec::new(), 2);
    o = msgp::AppendString(o, "FutureField");
    o = msgp::AppendMapHeader(o, 0);
    o = msgp::AppendString(o, "Bucket");
    o = msgp::AppendString(o, "b");
    let mut t = TierSrv::default();
    assert!(t.UnmarshalMsg(&o).unwrap().is_empty());
    assert_eq!(t.Bucket, "b");

    let packed = TierConfig { Version: "v1".into(), S3: Some(s3()), ..Default::default() }.MarshalMsg(Vec::new()).unwrap();
    for cut in truncations(&packed) {
        assert!(TierConfig::default().UnmarshalMsg(cut).is_err(), "{} bytes", cut.len());
    }
    let mut o = msgp::AppendMapHeader(Vec::new(), 1);
    o = msgp::AppendString(o, "Endpoint");
    o = msgp::AppendInt(o, 5);
    assert!(TierS3::default().UnmarshalMsg(&o).is_err());
    let mut o = msgp::AppendMapHeader(Vec::new(), 1);
    o = msgp::AppendString(o, "AWSRole");
    o = msgp::AppendString(o, "yes");
    assert!(TierS3::default().UnmarshalMsg(&o).is_err());
    let mut o = msgp::AppendMapHeader(Vec::new(), 1);
    o = msgp::AppendString(o, "AWSRoleDurationSeconds");
    o = msgp::AppendString(o, "soon");
    assert!(TierS3::default().UnmarshalMsg(&o).is_err());
    let mut o = msgp::AppendMapHeader(Vec::new(), 1);
    o = msgp::AppendString(o, "Type");
    o = msgp::AppendString(o, "s3");
    assert!(TierConfig::default().UnmarshalMsg(&o).is_err());
    for section in ["S3", "Azure", "GCS", "MinIO"] {
        let mut o = msgp::AppendMapHeader(Vec::new(), 1);
        o = msgp::AppendString(o, section);
        o = msgp::AppendInt(o, 1);
        assert!(TierConfig::default().UnmarshalMsg(&o).is_err(), "{}", section);
    }
    assert!(TierAzure::default().UnmarshalMsg(&[0x81, 0xa6, b'S', b'P', b'A', b'u', b't', b'h', 0x01]).is_err());
    assert!(TierGCS::default().UnmarshalMsg(&[0x01]).is_err());
}
