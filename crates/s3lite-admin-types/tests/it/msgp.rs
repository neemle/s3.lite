//! MessagePack codecs of the tier configuration and the site replication statistics (used by the bucket metadata and
//! the replication metrics files): round trips, tolerant readers, truncated input.
use s3lite_msgp as msgp;
use s3lite_admin_types::*;
use std::time::Duration;

fn truncations(packed: &[u8]) -> Vec<&[u8]> {
    (0..packed.len()).step_by(3.max(packed.len() / 40)).map(|n| &packed[..n]).collect()
}

#[test]
fn replication_statistics_round_trip() {
    let r = RStat { count: 2.5, bytes: 4096 };
    let mut back = RStat::default();
    assert!(back.unmarshal_msg(&r.marshal_msg(Vec::new()).unwrap()).unwrap().is_empty());
    assert_eq!(back, r);

    let t = TimedErrStats {
        last_minute: RStat { count: 1.0, bytes: 10 },
        last_hour: RStat { count: 2.0, bytes: 20 },
        totals: RStat { count: 3.0, bytes: 30 },
        err_counts: [("timeout".to_string(), 3), ("eof".to_string(), 1)].into_iter().collect(),
    };
    let packed = t.marshal_msg(Vec::new()).unwrap();
    let mut back = TimedErrStats::default();
    assert!(back.unmarshal_msg(&packed).unwrap().is_empty());
    assert_eq!(back, t);

    let l = LatencyStat { curr: Duration::from_millis(5), avg: Duration::from_millis(6), max: Duration::from_secs(1) };
    let mut back = LatencyStat::default();
    assert!(back.unmarshal_msg(&l.marshal_msg(Vec::new()).unwrap()).unwrap().is_empty());
    assert_eq!(back, l);
}

#[test]
fn statistics_readers_accept_the_json_spelling_and_skip_unknown_keys() {
    let mut o = msgp::append_map_header(Vec::new(), 3);
    o = msgp::append_string(o, "count");
    o = msgp::append_float64(o, 7.0);
    o = msgp::append_string(o, "unknown");
    o = msgp::append_string(o, "ignored");
    o = msgp::append_string(o, "bytes");
    o = msgp::append_int64(o, 9);
    let mut r = RStat::default();
    assert!(r.unmarshal_msg(&o).unwrap().is_empty());
    assert_eq!(r, RStat { count: 7.0, bytes: 9 });

    let mut o = msgp::append_map_header(Vec::new(), 5);
    for (k, c) in [("lastMinute", 1.0), ("lastHour", 2.0), ("totals", 3.0)] {
        o = msgp::append_string(o, k);
        o = RStat { count: c, bytes: 0 }.marshal_msg(o).unwrap();
    }
    o = msgp::append_string(o, "errCounts");
    o = msgp::append_nil(o);
    o = msgp::append_string(o, "extra");
    o = msgp::append_bool(o, true);
    let mut t = TimedErrStats::default();
    t.err_counts.insert("stale".into(), 1);
    assert!(t.unmarshal_msg(&o).unwrap().is_empty());
    assert_eq!((t.last_minute.count, t.last_hour.count, t.totals.count), (1.0, 2.0, 3.0));
    assert!(t.err_counts.is_empty(), "a nil map decodes as the empty one");

    let mut o = msgp::append_map_header(Vec::new(), 4);
    for (k, ns) in [("curr", 1i64), ("avg", 2), ("max", -5)] {
        o = msgp::append_string(o, k);
        o = msgp::append_duration(o, ns);
    }
    o = msgp::append_string(o, "other");
    o = msgp::append_int(o, 1);
    let mut l = LatencyStat::default();
    assert!(l.unmarshal_msg(&o).unwrap().is_empty());
    assert_eq!((l.curr, l.avg, l.max), (Duration::from_nanos(1), Duration::from_nanos(2), Duration::ZERO));
}

#[test]
fn truncated_or_mistyped_statistics_are_errors() {
    let t = TimedErrStats { err_counts: [("e".to_string(), 1)].into_iter().collect(), ..Default::default() };
    let packed = t.marshal_msg(Vec::new()).unwrap();
    for cut in truncations(&packed) {
        assert!(TimedErrStats::default().unmarshal_msg(cut).is_err(), "{} bytes", cut.len());
    }
    assert!(RStat::default().unmarshal_msg(&[0x01]).is_err());
    assert!(LatencyStat::default().unmarshal_msg(&[0x01]).is_err());
    let mut o = msgp::append_map_header(Vec::new(), 1);
    o = msgp::append_string(o, "ErrCounts");
    o = msgp::append_string(o, "not a map");
    assert!(TimedErrStats::default().unmarshal_msg(&o).is_err());
    let mut o = msgp::append_map_header(Vec::new(), 1);
    o = msgp::append_string(o, "ErrCounts");
    o = msgp::append_map_header(o, 1);
    o = msgp::append_string(o, "k");
    o = msgp::append_string(o, "v");
    assert!(TimedErrStats::default().unmarshal_msg(&o).is_err());
}

fn s3() -> TierS3 {
    TierS3 {
        endpoint: "e".into(),
        access_key: "ak".into(),
        secret_key: "sk".into(),
        bucket: "b".into(),
        prefix: "p".into(),
        region: "r".into(),
        storage_class: "sc".into(),
        aws_role: true,
        aws_role_web_identity_token_file: "f".into(),
        aws_role_arn: "arn".into(),
        aws_role_session_name: "sn".into(),
        aws_role_duration_seconds: 900,
        ..Default::default()
    }
}

#[test]
fn tier_sections_round_trip_through_msgp() {
    let sp = ServicePrincipalAuth { tenant_id: "t".into(), client_id: "c".into(), client_secret: "s".into() };
    let mut back = ServicePrincipalAuth::default();
    assert!(back.unmarshal_msg(&sp.marshal_msg(Vec::new()).unwrap()).unwrap().is_empty());
    assert_eq!(back, sp);

    let s3 = s3();
    let mut back = TierS3::default();
    assert!(back.unmarshal_msg(&s3.marshal_msg(Vec::new()).unwrap()).unwrap().is_empty());
    assert_eq!(back, s3);

    let az = TierAzure { endpoint: "e".into(), account_name: "n".into(), account_key: "k".into(), bucket: "b".into(), prefix: "p".into(), region: "r".into(), storage_class: "sc".into(), sp_auth: sp, ..Default::default() };
    let mut back = TierAzure::default();
    assert!(back.unmarshal_msg(&az.marshal_msg(Vec::new()).unwrap()).unwrap().is_empty());
    assert_eq!(back, az);

    let gcs = TierGCS { endpoint: "e".into(), creds: "c".into(), bucket: "b".into(), prefix: "p".into(), region: "r".into(), storage_class: "sc".into(), ..Default::default() };
    let mut back = TierGCS::default();
    assert!(back.unmarshal_msg(&gcs.marshal_msg(Vec::new()).unwrap()).unwrap().is_empty());
    assert_eq!(back, gcs);

    let server = TierSrv { endpoint: "e".into(), access_key: "a".into(), secret_key: "s".into(), bucket: "b".into(), prefix: "p".into(), region: "r".into(), ..Default::default() };
    let mut back = TierSrv::default();
    assert!(back.unmarshal_msg(&server.marshal_msg(Vec::new()).unwrap()).unwrap().is_empty());
    assert_eq!(back, server);
}

#[test]
fn tier_configs_keep_their_active_section_and_type() {
    let mut c = TierConfig { version: TIER_CONFIG_VER.into(), type_: S3, name: "WARM".into(), s3: Some(s3()), ..Default::default() };
    c.srv = Some(TierSrv { bucket: "sb".into(), ..Default::default() });
    c.azure = Some(TierAzure { bucket: "ab".into(), ..Default::default() });
    c.gcs = Some(TierGCS { bucket: "gb".into(), ..Default::default() });
    let packed = c.marshal_msg(Vec::new()).unwrap();
    let mut back = TierConfig { name: "stale".into(), ..Default::default() };
    assert!(back.unmarshal_msg(&packed).unwrap().is_empty());
    assert_eq!((back.version.as_str(), back.type_, back.name.as_str()), (TIER_CONFIG_VER, S3, "WARM"));
    assert_eq!(back.s3, c.s3);
    assert_eq!((back.azure.unwrap().bucket, back.gcs.unwrap().bucket, back.srv.unwrap().bucket), ("ab".to_string(), "gb".to_string(), "sb".to_string()));

    // absent sections are nil on the wire and stay None
    let bare = TierConfig { version: TIER_CONFIG_VER.into(), type_: UNSUPPORTED, ..Default::default() };
    let mut back = TierConfig::default();
    assert!(back.unmarshal_msg(&bare.marshal_msg(Vec::new()).unwrap()).unwrap().is_empty());
    assert!(back.s3.is_none() && back.azure.is_none() && back.gcs.is_none() && back.srv.is_none());
}

#[test]
fn tier_readers_skip_unknown_keys_and_reject_damage() {
    let mut o = msgp::append_map_header(Vec::new(), 2);
    o = msgp::append_string(o, "FutureField");
    o = msgp::append_map_header(o, 0);
    o = msgp::append_string(o, "Bucket");
    o = msgp::append_string(o, "b");
    let mut t = TierSrv::default();
    assert!(t.unmarshal_msg(&o).unwrap().is_empty());
    assert_eq!(t.bucket, "b");

    let packed = TierConfig { version: "v1".into(), s3: Some(s3()), ..Default::default() }.marshal_msg(Vec::new()).unwrap();
    for cut in truncations(&packed) {
        assert!(TierConfig::default().unmarshal_msg(cut).is_err(), "{} bytes", cut.len());
    }
    let mut o = msgp::append_map_header(Vec::new(), 1);
    o = msgp::append_string(o, "Endpoint");
    o = msgp::append_int(o, 5);
    assert!(TierS3::default().unmarshal_msg(&o).is_err());
    let mut o = msgp::append_map_header(Vec::new(), 1);
    o = msgp::append_string(o, "AWSRole");
    o = msgp::append_string(o, "yes");
    assert!(TierS3::default().unmarshal_msg(&o).is_err());
    let mut o = msgp::append_map_header(Vec::new(), 1);
    o = msgp::append_string(o, "AWSRoleDurationSeconds");
    o = msgp::append_string(o, "soon");
    assert!(TierS3::default().unmarshal_msg(&o).is_err());
    let mut o = msgp::append_map_header(Vec::new(), 1);
    o = msgp::append_string(o, "Type");
    o = msgp::append_string(o, "s3");
    assert!(TierConfig::default().unmarshal_msg(&o).is_err());
    for section in ["S3", "Azure", "GCS", "MinIO"] {
        let mut o = msgp::append_map_header(Vec::new(), 1);
        o = msgp::append_string(o, section);
        o = msgp::append_int(o, 1);
        assert!(TierConfig::default().unmarshal_msg(&o).is_err(), "{}", section);
    }
    assert!(TierAzure::default().unmarshal_msg(&[0x81, 0xa6, b'S', b'P', b'A', b'u', b't', b'h', 0x01]).is_err());
    assert!(TierGCS::default().unmarshal_msg(&[0x01]).is_err());
}
