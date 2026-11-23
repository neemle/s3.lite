//! MessagePack codecs of the tier configuration and the site replication statistics (used by the bucket metadata and
//! the replication metrics files): round trips, tolerant readers, truncated input.
use s3lite_msgp as msgp;
use s3lite_admin_types::{LatencyStat, ProxyMetric, RStat, TimedErrStats};
use s3lite_admin_types::tier::{
    S3, ServicePrincipalAuth, TIER_CONFIG_VER, TierAzure, TierConfig, TierGCS, TierS3, TierSrv,
    UNSUPPORTED,
};
use base64::Engine as _;
use std::time::Duration;

fn truncations(packed: &[u8]) -> Vec<&[u8]> {
    (0..packed.len()).step_by(3.max(packed.len() / 40)).map(|n| &packed[..n]).collect()
}

#[test]
fn replication_statistics_round_trip() {
    let r_stat = RStat { count: 2.5, bytes: 4096 };
    let mut back = RStat::default();
    assert!(back.unmarshal_msg(&r_stat.marshal_msg(Vec::new()).unwrap()).unwrap().is_empty());
    assert_eq!(back, r_stat);

    let timed_err_stats = TimedErrStats {
        last_minute: RStat { count: 1.0, bytes: 10 },
        last_hour: RStat { count: 2.0, bytes: 20 },
        totals: RStat { count: 3.0, bytes: 30 },
        err_counts: [("timeout".to_string(), 3), ("eof".to_string(), 1)].into_iter().collect(),
    };
    let packed = timed_err_stats.marshal_msg(Vec::new()).unwrap();
    let mut back = TimedErrStats::default();
    assert!(back.unmarshal_msg(&packed).unwrap().is_empty());
    assert_eq!(back, timed_err_stats);

    let latency_stat = LatencyStat { curr: Duration::from_millis(5), avg: Duration::from_millis(6), max: Duration::from_secs(1) };
    let mut back = LatencyStat::default();
    assert!(back.unmarshal_msg(&latency_stat.marshal_msg(Vec::new()).unwrap()).unwrap().is_empty());
    assert_eq!(back, latency_stat);
}

fn check_r_stat_reader() {
    let mut test_append_map_header = msgp::append_map_header(Vec::new(), 3);
    test_append_map_header = msgp::append_string(test_append_map_header, "count");
    test_append_map_header = msgp::append_float64(test_append_map_header, 7.0);
    test_append_map_header = msgp::append_string(test_append_map_header, "unknown");
    test_append_map_header = msgp::append_string(test_append_map_header, "ignored");
    test_append_map_header = msgp::append_string(test_append_map_header, "bytes");
    test_append_map_header = msgp::append_int64(test_append_map_header, 9);
    let mut r_stat = RStat::default();
    assert!(r_stat.unmarshal_msg(&test_append_map_header).unwrap().is_empty());
    assert_eq!(r_stat, RStat { count: 7.0, bytes: 9 });
}

fn check_timed_err_stats_reader() {
    let mut test_append_map_header = msgp::append_map_header(Vec::new(), 5);
    for (k, count) in [("lastMinute", 1.0), ("lastHour", 2.0), ("totals", 3.0)] {
        test_append_map_header = msgp::append_string(test_append_map_header, k);
        test_append_map_header = RStat { count: count, bytes: 0 }.marshal_msg(test_append_map_header).unwrap();
    }
    test_append_map_header = msgp::append_string(test_append_map_header, "errCounts");
    test_append_map_header = msgp::append_nil(test_append_map_header);
    test_append_map_header = msgp::append_string(test_append_map_header, "extra");
    test_append_map_header = msgp::append_bool(test_append_map_header, true);
    let mut timed_err_stats = TimedErrStats::default();
    timed_err_stats.err_counts.insert("stale".into(), 1);
    assert!(timed_err_stats.unmarshal_msg(&test_append_map_header).unwrap().is_empty());
    assert_eq!((timed_err_stats.last_minute.count, timed_err_stats.last_hour.count, timed_err_stats.totals.count), (1.0, 2.0, 3.0));
    assert!(timed_err_stats.err_counts.is_empty(), "a nil map decodes as the empty one");
}

fn check_latency_stat_reader() {
    let mut test_append_map_header = msgp::append_map_header(Vec::new(), 4);
    for (k, ns) in [("curr", 1i64), ("avg", 2), ("max", -5)] {
        test_append_map_header = msgp::append_string(test_append_map_header, k);
        test_append_map_header = msgp::append_duration(test_append_map_header, ns);
    }
    test_append_map_header = msgp::append_string(test_append_map_header, "other");
    test_append_map_header = msgp::append_int(test_append_map_header, 1);
    let mut latency_stat = LatencyStat::default();
    assert!(latency_stat.unmarshal_msg(&test_append_map_header).unwrap().is_empty());
    assert_eq!((latency_stat.curr, latency_stat.avg, latency_stat.max), (Duration::from_nanos(1), Duration::from_nanos(2), Duration::ZERO));
}

#[test]
fn statistics_readers_accept_the_json_spelling_and_skip_unknown_keys() {
    check_r_stat_reader();
    check_timed_err_stats_reader();
    check_latency_stat_reader();
}

#[test]
fn truncated_or_mistyped_statistics_are_errors() {
    let timed_err_stats = TimedErrStats { err_counts: [("e".to_string(), 1)].into_iter().collect(), ..Default::default() };
    let packed = timed_err_stats.marshal_msg(Vec::new()).unwrap();
    for cut in truncations(&packed) {
        assert!(TimedErrStats::default().unmarshal_msg(cut).is_err(), "{} bytes", cut.len());
    }
    assert!(RStat::default().unmarshal_msg(&[0x01]).is_err());
    assert!(LatencyStat::default().unmarshal_msg(&[0x01]).is_err());
    let mut test_append_map_header = msgp::append_map_header(Vec::new(), 1);
    test_append_map_header = msgp::append_string(test_append_map_header, "ErrCounts");
    test_append_map_header = msgp::append_string(test_append_map_header, "not a map");
    assert!(TimedErrStats::default().unmarshal_msg(&test_append_map_header).is_err());
    let mut test_append_map_header = msgp::append_map_header(Vec::new(), 1);
    test_append_map_header = msgp::append_string(test_append_map_header, "ErrCounts");
    test_append_map_header = msgp::append_map_header(test_append_map_header, 1);
    test_append_map_header = msgp::append_string(test_append_map_header, "k");
    test_append_map_header = msgp::append_string(test_append_map_header, "v");
    assert!(TimedErrStats::default().unmarshal_msg(&test_append_map_header).is_err());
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
    let mut tier_config = TierConfig { version: TIER_CONFIG_VER.into(), type_: S3, name: "WARM".into(), s3: Some(s3()), ..Default::default() };
    tier_config.srv = Some(TierSrv { bucket: "sb".into(), ..Default::default() });
    tier_config.azure = Some(TierAzure { bucket: "ab".into(), ..Default::default() });
    tier_config.gcs = Some(TierGCS { bucket: "gb".into(), ..Default::default() });
    let packed = tier_config.marshal_msg(Vec::new()).unwrap();
    let mut back = TierConfig { name: "stale".into(), ..Default::default() };
    assert!(back.unmarshal_msg(&packed).unwrap().is_empty());
    assert_eq!((back.version.as_str(), back.type_, back.name.as_str()), (TIER_CONFIG_VER, S3, "WARM"));
    assert_eq!(back.s3, tier_config.s3);
    assert_eq!((back.azure.unwrap().bucket, back.gcs.unwrap().bucket, back.srv.unwrap().bucket), ("ab".to_string(), "gb".to_string(), "sb".to_string()));

    // absent sections are nil on the wire and stay None
    let bare = TierConfig { version: TIER_CONFIG_VER.into(), type_: UNSUPPORTED, ..Default::default() };
    let mut back = TierConfig::default();
    assert!(back.unmarshal_msg(&bare.marshal_msg(Vec::new()).unwrap()).unwrap().is_empty());
    assert!(back.s3.is_none() && back.azure.is_none() && back.gcs.is_none() && back.srv.is_none());
}

fn check_tier_srv_skips_unknown_key() {
    let mut test_append_map_header = msgp::append_map_header(Vec::new(), 2);
    test_append_map_header = msgp::append_string(test_append_map_header, "FutureField");
    test_append_map_header = msgp::append_map_header(test_append_map_header, 0);
    test_append_map_header = msgp::append_string(test_append_map_header, "Bucket");
    test_append_map_header = msgp::append_string(test_append_map_header, "b");
    let mut tier_srv = TierSrv::default();
    assert!(tier_srv.unmarshal_msg(&test_append_map_header).unwrap().is_empty());
    assert_eq!(tier_srv.bucket, "b");
}

fn check_tier_s3_rejects_mistyped_fields() {
    let mut test_append_map_header = msgp::append_map_header(Vec::new(), 1);
    test_append_map_header = msgp::append_string(test_append_map_header, "Endpoint");
    test_append_map_header = msgp::append_int(test_append_map_header, 5);
    assert!(TierS3::default().unmarshal_msg(&test_append_map_header).is_err());
    let mut test_append_map_header = msgp::append_map_header(Vec::new(), 1);
    test_append_map_header = msgp::append_string(test_append_map_header, "AWSRole");
    test_append_map_header = msgp::append_string(test_append_map_header, "yes");
    assert!(TierS3::default().unmarshal_msg(&test_append_map_header).is_err());
    let mut test_append_map_header = msgp::append_map_header(Vec::new(), 1);
    test_append_map_header = msgp::append_string(test_append_map_header, "AWSRoleDurationSeconds");
    test_append_map_header = msgp::append_string(test_append_map_header, "soon");
    assert!(TierS3::default().unmarshal_msg(&test_append_map_header).is_err());
}

fn check_tier_config_rejects_mistyped_fields() {
    let mut test_append_map_header = msgp::append_map_header(Vec::new(), 1);
    test_append_map_header = msgp::append_string(test_append_map_header, "Type");
    test_append_map_header = msgp::append_string(test_append_map_header, "s3");
    assert!(TierConfig::default().unmarshal_msg(&test_append_map_header).is_err());
    for section in ["S3", "Azure", "GCS", "MinIO"] {
        let mut test_append_map_header = msgp::append_map_header(Vec::new(), 1);
        test_append_map_header = msgp::append_string(test_append_map_header, section);
        test_append_map_header = msgp::append_int(test_append_map_header, 1);
        assert!(TierConfig::default().unmarshal_msg(&test_append_map_header).is_err(), "{}", section);
    }
}

#[test]
fn tier_readers_skip_unknown_keys_and_reject_damage() {
    check_tier_srv_skips_unknown_key();

    let packed = TierConfig { version: "v1".into(), s3: Some(s3()), ..Default::default() }.marshal_msg(Vec::new()).unwrap();
    for cut in truncations(&packed) {
        assert!(TierConfig::default().unmarshal_msg(cut).is_err(), "{} bytes", cut.len());
    }
    check_tier_s3_rejects_mistyped_fields();
    check_tier_config_rejects_mistyped_fields();
    assert!(TierAzure::default().unmarshal_msg(&[0x81, 0xa6, b'S', b'P', b'A', b'u', b't', b'h', 0x01]).is_err());
    assert!(TierGCS::default().unmarshal_msg(&[0x01]).is_err());
}

/// Every strict prefix of an encoding promises more than it holds: decoding it fails wherever it is cut.
fn every_cut_fails<T: Default>(packed: &[u8], mut decode: impl FnMut(&mut T, &[u8]) -> bool) {
    for cut in 0..packed.len() {
        assert!(!decode(&mut T::default(), &packed[..cut]), "{cut} of {} bytes decoded", packed.len());
    }
    assert!(decode(&mut T::default(), packed), "the whole encoding decodes");
}

/// A map with one key that no type knows and a value that is cut short, so that skipping it fails.
const UNKNOWN_KEY_WITH_A_CUT_VALUE: [u8; 7] = [0x81, 0xa3, b'z', b'z', b'z', 0xcd, 0x01];

#[test]
fn every_cut_of_a_statistics_or_tier_encoding_is_an_error() {
    let r_stat = RStat { count: 2.5, bytes: 4096 };
    every_cut_fails::<RStat>(&r_stat.marshal_msg(Vec::new()).unwrap(), |value, bytes| value.unmarshal_msg(bytes).is_ok());
    let timed = TimedErrStats { last_minute: r_stat.clone(), last_hour: r_stat.clone(), totals: r_stat, err_counts: [("timeout".to_string(), 3)].into_iter().collect() };
    every_cut_fails::<TimedErrStats>(&timed.marshal_msg(Vec::new()).unwrap(), |value, bytes| value.unmarshal_msg(bytes).is_ok());
    let latency = LatencyStat { curr: Duration::from_millis(5), avg: Duration::from_millis(6), max: Duration::from_secs(1) };
    every_cut_fails::<LatencyStat>(&latency.marshal_msg(Vec::new()).unwrap(), |value, bytes| value.unmarshal_msg(bytes).is_ok());
    let proxy = ProxyMetric { put_tag_total: 1, get_tag_total: 2, rmv_tag_total: 3, ..Default::default() };
    every_cut_fails::<ProxyMetric>(&proxy.marshal_msg(Vec::new()).unwrap(), |value, bytes| value.unmarshal_msg(bytes).is_ok());
    let tiers = TierConfig {
        version: "v1".into(),
        s3: Some(s3()),
        azure: Some(TierAzure { endpoint: "e".into(), ..Default::default() }),
        gcs: Some(TierGCS { endpoint: "e".into(), ..Default::default() }),
        srv: Some(TierSrv { endpoint: "e".into(), ..Default::default() }),
        ..Default::default()
    };
    every_cut_fails::<TierConfig>(&tiers.marshal_msg(Vec::new()).unwrap(), |value, bytes| value.unmarshal_msg(bytes).is_ok());

    assert!(RStat::default().unmarshal_msg(&UNKNOWN_KEY_WITH_A_CUT_VALUE).is_err());
    assert!(TimedErrStats::default().unmarshal_msg(&UNKNOWN_KEY_WITH_A_CUT_VALUE).is_err());
    assert!(LatencyStat::default().unmarshal_msg(&UNKNOWN_KEY_WITH_A_CUT_VALUE).is_err());
    assert!(ProxyMetric::default().unmarshal_msg(&UNKNOWN_KEY_WITH_A_CUT_VALUE).is_err());
    assert!(TierS3::default().unmarshal_msg(&UNKNOWN_KEY_WITH_A_CUT_VALUE).is_err());
}
