use s3lite_api::cmd::*;
use s3lite_types::cmd::*;
use s3lite_msgp as msgp;
use s3lite_time::Timestamp;
use crate::replication_assert::{assert_sr_metric_roundtrip, assert_sr_metrics_summary_roundtrip, bare_sr_stats, build_sr_metric, cat, msgp_str, own_state};
use crate::xor_shift::XorShift;
use crate::time_field::TimeField;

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
    let metric_description = MetricDescription { namespace: crate::vendor_fixture::compat_vendor_name().into(), subsystem: "s3".into(), name: "requests".into(), help: "h".into(), type_: "counterMetric".into() };
    let description_encoded = metric_description.marshal_msg(Vec::new()).unwrap();
    assert_eq!(description_encoded, cat(&[&[0x85], &msgp_str("Namespace"), &msgp_str(&crate::vendor_fixture::compat_vendor_name()), &msgp_str("Subsystem"), &msgp_str("s3"), &msgp_str("Name"), &msgp_str("requests"), &msgp_str("Help"), &msgp_str("h"), &msgp_str("Type"), &msgp_str("counterMetric")]));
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

fn assert_wire_spelled_tier_config_decodes() {
    // A reference writer that spells every key (no omitempty), including nil pointers, decodes the
    // same
    let full = cat(&[
        &[0x81], &msgp_str("Tiers"), &[0x81], &msgp_str("COLD"),
        &[0x87], &msgp_str("Version"), &msgp_str("v1"), &msgp_str("Type"), &[0x02], &msgp_str("Name"), &msgp_str("COLD"),
        &msgp_str("S3"), &[0xc0], &msgp_str("Azure"), &[0x82], &msgp_str("Name"), &msgp_str("COLD"), &msgp_str("Bucket"), &msgp_str("c"),
        &msgp_str("GCS"), &[0xc0], &msgp_str(&crate::vendor_fixture::compat_vendor().brand()), &[0xc0],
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
fn tier_config_mgr_uses_the_reference_key() {
    let encoded = encode_warm_tier_mgr();
    assert_warm_tier_decodes(&encoded);
    assert_wire_spelled_tier_config_decodes();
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

fn random_wire_string_input(rng: &mut XorShift, index: i32) -> Vec<u8> {
    let len = (rng.next_value() % 24) as usize;
    let mut input: Vec<u8> = (0..len).map(|_| random_input_byte(rng)).collect();
    if index % 7 == 0 {
        input.extend_from_slice("héllo €".as_bytes());
    }
    input
}

fn assert_wire_string_round_trip(input: &[u8]) {
    let state = msgp::wire_string_from_bytes(input);
    assert_eq!(&msgp::wire_string_to_bytes(&state)[..], input, "round trip of {input:02x?}");
    // and through the msgp string encoding
    let enc = msgp::append_string_from_bytes(Vec::new(), input);
    let (dec, rest) = msgp::read_string_bytes(&enc).unwrap();
    assert!(rest.is_empty());
    assert_eq!(dec, state);
    assert_eq!(msgp::append_string(Vec::new(), &dec), enc, "re-encoded bytes differ for {input:02x?}");
}

#[test]
fn reference_string_bytes_roundtrip_for_any_bytes() {
    // deterministic pseudo random inputs, biased towards high bytes and the escape marker bytes (EF B7 90)
    let mut rng = XorShift { state: 0x9e3779b97f4a7c15 };
    for i in 0..20000 {
        let input = random_wire_string_input(&mut rng, i);
        assert_wire_string_round_trip(&input);
    }
    // valid UTF-8 without the marker is untouched
    assert_eq!(msgp::wire_string_from_bytes("plain é€".as_bytes()), "plain é€");
}

#[test]
fn non_utf8_user_metadata_survives_xl_meta() {
    // xl.meta written by the reference with a MetaUser value that is not UTF-8 (a string holds any
    // bytes)
    let raw: &[u8] = &[b'a', 0xff, 0xfe, b'z', 0xc3];
    let mut xl_meta_v2_object = XlMetaV2Object::default();
    xl_meta_v2_object.meta_user.insert("x-amz-meta-bin".to_string(), msgp::wire_string_from_bytes(raw));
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
        assert_eq!(&msgp::wire_string_to_bytes(&file_info.metadata["x-amz-meta-bin"])[..], raw);
    }
    // the signature hashes the reference bytes, not the escaped spelling
    let h1 = back.header();
    let mut other = XlMetaV2Version::default();
    other.unmarshal_msg(&encoded).unwrap();
    assert_eq!(other.header().signature, h1.signature);
}

#[test]
fn unset_time_reads_like_the_reference_zero_time() {
    use chrono::TimeZone;
    // JSON: an unset value is the reference's zero time, year 1, and year 1 reads back as unset
    assert_eq!(serde_json::to_string(&TimeField::default()).unwrap(), r#"{"t":"0001-01-01T00:00:00Z"}"#);
    let back: TimeField = serde_json::from_str(r#"{"t":"0001-01-01T00:00:00Z"}"#).unwrap();
    assert_eq!(back, TimeField::default());
    // a real time uses the reference's RFC3339Nano spelling (no trailing zeros of the fraction)
    let w = TimeField { timestamp: chrono::Utc.timestamp_opt(1_700_000_000, 120_000_000).unwrap().into() };
    assert_eq!(serde_json::to_string(&w).unwrap(), r#"{"t":"2023-11-14T22:13:20.12Z"}"#);
    let w = TimeField { timestamp: chrono::Utc.timestamp_opt(1_700_000_000, 0).unwrap().into() };
    assert_eq!(serde_json::to_string(&w).unwrap(), r#"{"t":"2023-11-14T22:13:20Z"}"#);
    // only year 1 is zero: the unix epoch and the 1970 sentinel of xl.meta v0 are real times
    assert!(msgp::time_is_wire_zero(&Timestamp::default()));
    assert!(!msgp::time_is_wire_zero(&Timestamp::epoch()));
    assert!(!msgp::time_is_wire_zero(&chrono::Utc.timestamp_opt(0, 1).unwrap().into()));
}

fn tier_manager_over(app: &'static AppState) -> TierConfigMgr {
    new_tier_config_mgr(&app.repl, app.host_ports())
}
