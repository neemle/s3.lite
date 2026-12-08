use s3lite_admin_types::*;
use s3lite_admin_types::nullable_map::{WireMap, null_if_empty_vec, vec_null_ok};
use std::collections::HashMap;
use std::time::Duration;

pub(super) fn json<T: serde::Serialize>(value: &T) -> String {
    serde_json::to_string(value).unwrap()
}

#[test]
fn kernel_versions_pack_major_minor_patch() {
    use s3lite_admin_types::kernel::*;
    assert_eq!(version_from_release("5.15.0-91-generic"), (5 << 16) | (15 << 8));
    assert_eq!(version_from_release("6.1.2"), (6 << 16) | (1 << 8) | 2);
    assert_eq!(version_from_release("6"), 6 << 16);
    assert_eq!(version_from_release("999.1.1"), (255 << 16) | (1 << 8) | 1);
    assert_eq!(version_from_release("generic"), 0);
    assert_eq!(version_from_release(""), 0);
    {
        assert!(current_kernel_version() > 0);
    }
}

#[test]
fn config_value_helpers() {
    assert_eq!(sanitize_value("  \"quoted\"  "), "quoted");
    assert_eq!(sanitize_value("'single'"), "single");
    assert_eq!(sanitize_value("plain"), "plain");
    assert_eq!(sanitize_value("\"'both'\""), "both");
    assert!(has_space("a b"));
    assert!(has_space("a\tb"));
    assert!(!has_space("ab"));
    assert!(SUB_SYSTEMS.includes(NOTIFY_KAFKA_SUB_SYS));
    assert!(SUB_SYSTEMS.includes(IDENTITY_PLUGIN_SUB_SYS));
    assert!(!SUB_SYSTEMS.includes("nothing"));
    assert!(VALID_IDP_CONFIG_TYPES.includes(OPENID_IDP_CFG));
    assert!(VALID_IDP_CONFIG_TYPES.includes(LDAPIDP_CFG));
    assert!(!VALID_IDP_CONFIG_TYPES.includes("saml"));
}

#[test]
fn reference_map_nil_empty_and_sorted() {
    let nil: WireMap<String, i32> = WireMap::default();
    let mut made: WireMap<String, i32> = WireMap::make();
    assert!(nil.is_nil() && !made.is_nil() && WireMap::<String, i32>::nil().is_nil());
    assert_eq!(json(&nil), "null");
    assert_eq!(json(&made), "{}");
    made.insert("b".into(), 2);
    made.insert("a".into(), 1);
    assert_eq!(json(&made), r#"{"a":1,"b":2}"#);
    assert!(serde_json::from_str::<WireMap<String, i32>>("null").unwrap().is_nil());
    assert_eq!(serde_json::from_str::<WireMap<String, i32>>(r#"{"a":1,"b":2}"#).unwrap(), made);
    assert_eq!(made.len(), 2);
    assert_eq!(made.get("a"), Some(&1));
    let from: WireMap<String, i32> = HashMap::from([("z".to_string(), 26)]).into();
    assert!(!from.is_nil());
    let collected: WireMap<String, i32> = [("k".to_string(), 1)].into_iter().collect();
    assert_eq!((&collected).into_iter().count(), 1);
    assert_eq!(collected.into_iter().collect::<Vec<_>>(), vec![("k".to_string(), 1)]);
    assert!(nil == WireMap::default());
    assert!(from != made);
}

#[test]
fn nil_vectors_are_null_on_the_wire() {
    #[derive(serde::Serialize, serde::Deserialize, Default, PartialEq, Debug)]
    struct Holder {
        #[serde(rename = "v", serialize_with = "null_if_empty_vec", deserialize_with = "vec_null_ok")]
        bytes: Vec<u8>,
    }
    assert_eq!(json(&Holder::default()), r#"{"v":null}"#);
    assert_eq!(json(&Holder { bytes: vec![1] }), r#"{"v":[1]}"#);
    assert_eq!(serde_json::from_str::<Holder>(r#"{"v":null}"#).unwrap(), Holder::default());
    assert_eq!(serde_json::from_str::<Holder>(r#"{"v":[2]}"#).unwrap().bytes, vec![2]);
}

#[test]
fn trace_types_are_a_bit_mask() {
    let mut trace_type = TraceType::default();
    trace_type.set_if(false, TRACE_S3);
    assert_eq!(trace_type.mask(), 0);
    trace_type.set_if(true, TRACE_S3);
    trace_type.merge(TRACE_OS);
    trace_type |= TRACE_KMS;
    assert!(trace_type.includes(TRACE_S3 | TRACE_OS) && trace_type.overlaps(TRACE_KMS) && !trace_type.includes(TRACE_ILM) && !trace_type.overlaps(TRACE_ILM));
    assert!(!trace_type.single_type() && TRACE_S3.single_type() && !TraceType(0).single_type());
    assert_eq!((trace_type & TRACE_OS), TRACE_OS);
    assert_eq!((!TRACE_ALL).0 & TRACE_ALL.0, 0);
    assert_eq!(TRACE_BATCH, TRACE_BATCH_REPLICATION | TRACE_BATCH_KEY_ROTATION | TRACE_BATCH_EXPIRE);
    let mut other_trace_type = TraceType::default();
    other_trace_type.from_uint64(5);
    assert_eq!(other_trace_type, TRACE_OS | TRACE_S3);
    assert_eq!(TraceInfo { trace_type: TRACE_S3, ..Default::default() }.mask(), TRACE_S3.0);
    use s3lite_kernel::domain::kernel::pubsub::Maskable;
    assert_eq!(Maskable::mask(&TRACE_STORAGE), 2);
    assert_eq!(Maskable::mask(&TraceInfo { trace_type: TRACE_ILM, ..Default::default() }), TRACE_ILM.0);
}

#[test]
fn trace_type_names() {
    let all = [
        (TRACE_OS, "os"),
        (TRACE_STORAGE, "storage"),
        (TRACE_S3, "s3"),
        (TRACE_INTERNAL, "internal"),
        (TRACE_SCANNER, "scanner"),
        (TRACE_DECOMMISSION, "decommission"),
        (TRACE_HEALING, "healing"),
        (TRACE_BATCH_REPLICATION, "batch-replication"),
        (TRACE_BATCH_KEY_ROTATION, "batch-keyrotation"),
        (TRACE_BATCH_EXPIRE, "batch-expire"),
        (TRACE_REBALANCE, "rebalance"),
        (TRACE_REPLICATION_RESYNC, "replication-resync"),
        (TRACE_BOOTSTRAP, "bootstrap"),
        (TRACE_ILM, "ilm"),
        (TRACE_KMS, "kms"),
    ];
    for (token, name) in all {
        assert_eq!(token.string(), name);
        assert_eq!(token.to_string(), name);
    }
    assert_eq!(TRACE_ALL.string(), "");
    assert_eq!(TRACE_ALL.0, (1 << 16) - 1);
}

fn build_all_trace_options() -> ServiceTraceOpts {
    ServiceTraceOpts {
        s3: true,
        internal: true,
        storage: true,
        os: true,
        scanner: true,
        decommission: true,
        healing: true,
        batch_replication: true,
        batch_key_rotation: true,
        batch_expire: true,
        rebalance: true,
        replication_resync: true,
        bootstrap: true,
        ilm: true,
        kms: true,
        only_errors: true,
        threshold: Duration::from_millis(1500),
    }
}

#[test]
fn trace_options_map_to_types_and_query_parameters() {
    let options = build_all_trace_options();
    assert_eq!(options.trace_types().0, TRACE_ALL.0 & !(1 << 13), "bit 13 (the removed FTP trace) is reserved");
    let mut legacy_ftp = ServiceTraceOpts::default();
    legacy_ftp.parse_form(&|key| if key == "ftp" { "true".to_string() } else { String::new() }).unwrap();
    assert_eq!(legacy_ftp, ServiceTraceOpts::default(), "the ftp query parameter is ignored");
    assert_eq!(ServiceTraceOpts::default().trace_types(), TraceType(0));
    let mut back = ServiceTraceOpts::default();
    back.parse_form(&|key| match key {
        "threshold" => "1500ms".to_string(),
        "batch-keyrotation" => "true".to_string(),
        _ => String::new(),
    })
    .unwrap();
    assert_eq!((back.batch_key_rotation, back.threshold), (true, Duration::from_millis(1500)));
    assert!(ServiceTraceOpts::default().parse_form(&|key| if key == "threshold" { "bogus".to_string() } else { String::new() }).is_err());
}

#[test]
fn trace_info_wire_shape_matches_the_reference() {
    let ti = TraceInfo { trace_type: TRACE_S3, node_name: "n".into(), duration: Duration::from_nanos(7), bytes: 3, custom: HashMap::from([("b".into(), "2".into()), ("a".into(), "1".into())]), ..Default::default() };
    let value: serde_json::Value = serde_json::to_value(&ti).unwrap();
    assert_eq!((value["type"].as_u64(), value["dur"].as_i64(), value["bytes"].as_i64()), (Some(4), Some(7), Some(3)));
    assert_eq!(json(&value["custom"]), r#"{"a":"1","b":"2"}"#);
    assert!(value.get("msg").is_none() && value.get("http").is_none());
    let back: TraceInfo = serde_json::from_value(value).unwrap();
    assert_eq!(back, ti);
    let neg: TraceCallStats = serde_json::from_str(r#"{"latency":-5}"#).unwrap();
    assert_eq!(neg.latency, Duration::ZERO);
    let nil_custom: TraceInfo = serde_json::from_str(r#"{"custom":null}"#).unwrap();
    assert!(nil_custom.custom.is_empty());
    let body = TraceRequestInfo { body: b"hi".to_vec(), ..Default::default() };
    assert!(json(&body).contains(r#""body":"aGk=""#));
    assert!(serde_json::from_str::<TraceRequestInfo>(r#"{"body":null}"#).unwrap().body.is_empty());
    assert!(serde_json::from_str::<TraceRequestInfo>(r#"{"body":"***"}"#).is_err());
}

#[test]
fn log_masks_and_kinds() {
    assert_eq!(LOG_MASK_ALL.string(), format!("{},application,fatal,warning,error,event,info", LOG_KIND_SRV.get().to_lowercase()));
    assert_eq!(LOG_MASK_ERROR.to_string(), "error");
    assert_eq!(LogMask(0).string(), "");
    assert!(LOG_MASK_ALL.includes(LOG_MASK_INFO) && !LOG_MASK_INFO.includes(LOG_MASK_ALL));
    assert_eq!(LOG_MASK_WARNING.mask(), 8);
    assert!(LogMask(0) == 0i32 && LogMask(0) == 0i64 && LogMask(2) == 2u64 && !(LogMask(2) == 3i32));
    let cases = [
        (LOG_KIND_SRV.get(), LOG_MASK_SRV),
        (LOG_KIND_APPLICATION, LOG_MASK_APPLICATION),
        (LOG_KIND_FATAL, LOG_MASK_FATAL),
        (LOG_KIND_WARNING, LOG_MASK_WARNING),
        (LOG_KIND_ERROR, LOG_MASK_ERROR),
        (LOG_KIND_EVENT, LOG_MASK_EVENT),
        (LOG_KIND_INFO, LOG_MASK_INFO),
        (LOG_KIND_ALL, LOG_MASK_ALL),
        ("other", LOG_MASK_ALL),
    ];
    for (k, message) in cases {
        assert_eq!(LogKind::from(k).log_mask(), message, "{k}");
    }
    assert_eq!(LogKind::from(String::from("X")).string(), "X");
    use s3lite_kernel::domain::kernel::pubsub::Maskable;
    assert_eq!(Maskable::mask(&LOG_MASK_INFO), 64);
}

#[test]
fn console_log_entries_filter_by_node_and_level() {
    use s3lite_admin_types::logger::log::{Entry, Info};
    let mut info = Info::default();
    info.entry.level = LOG_KIND_ERROR.to_string();
    info.node_name = "Node1".into();
    assert_eq!(info.mask(), LOG_MASK_ERROR.0);
    assert!(info.send_log("", LOG_MASK_ALL));
    assert!(!info.send_log("node1", LOG_MASK_ALL)); // zero time: not a real entry of that node
    info.entry.time = serde_json::from_str("\"2024-01-01T00:00:00Z\"").unwrap();
    assert!(info.send_log("node1", LOG_MASK_ALL));
    assert!(!info.send_log("node2", LOG_MASK_ALL));
    assert!(!info.send_log("", LOG_MASK_INFO));
    use s3lite_kernel::domain::kernel::pubsub::Maskable;
    assert_eq!(Maskable::mask(&info), LOG_MASK_ERROR.0);
    let entry = Entry::default();
    assert_eq!(json(&entry).contains("\"level\""), true);
}

#[test]
fn tier_type_names_roundtrip() {
    for (token, n) in [(S3, "s3"), (AZURE, "azure"), (GCS, "gcs"), (SRV, "s3lite"), (UNSUPPORTED, "unsupported")] {
        assert_eq!(token.string(), n);
        assert_eq!(token.to_string(), n);
        assert_eq!(json(&token), format!("\"{n}\""));
        assert_eq!(serde_json::from_str::<TierType>(&json(&token)).unwrap(), token);
    }
    assert_eq!(TierType::default(), UNSUPPORTED);
    for alias in ["S3", "Azure", "GCS", "S3lite"] {
        assert_ne!(TierType::from_name(alias), UNSUPPORTED);
    }
    assert_eq!(TierType::from_name("tape"), UNSUPPORTED);
}
