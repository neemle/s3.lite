//! Hand written logic of the contract that is not plain serde: kernel versions, config constants, trace and log masks,
//! tier configuration, bucket targets and quotas, batch job types, GoMap and the speedtest timings.
use s3lite_admin_types::QuotaType;
use s3lite_admin_types::ServiceType;
use s3lite_admin_types::gomap::{null_if_empty_vec, vec_null_ok, GoMap};
use s3lite_admin_types::{
    ARN, BANDWIDTH_LIMIT_UPDATE_TYPE, BucketQuota, BucketTarget, BucketTargets,
    CONFIGURATION_UPDATE_TYPE, CREDENTIALS_UPDATE_TYPE, HARD_QUOTA,
    HEALTH_CHECK_DURATION_UPDATE_TYPE, LDAPIDP_CFG, OPENID_IDP_CFG, PATH_UPDATE_TYPE,
    PROXY_UPDATE_TYPE, ProxyMetric, ReplProxyMetric, SYNC_UPDATE_TYPE, SpeedTestStatServer,
    SpeedTestStats, TimeDurations, Timings, VALID_IDP_CONFIG_TYPES, get_target_update_ops, info,
    parse_arn,
};
use s3lite_admin_types::batch::{
    BATCH_JOB_CATALOG, BATCH_JOB_EXPIRE, BATCH_JOB_KEY_ROTATE, BATCH_JOB_REPLICATE, BatchJobType,
    ListBatchJobsResult,
};
use s3lite_admin_types::logger::{
    LOG_KIND_ALL, LOG_KIND_APPLICATION, LOG_KIND_ERROR, LOG_KIND_EVENT, LOG_KIND_FATAL,
    LOG_KIND_INFO, LOG_KIND_SRV, LOG_KIND_WARNING, LOG_MASK_ALL, LOG_MASK_APPLICATION,
    LOG_MASK_ERROR, LOG_MASK_EVENT, LOG_MASK_FATAL, LOG_MASK_INFO, LOG_MASK_SRV, LOG_MASK_WARNING,
    LogKind, LogMask,
};
use s3lite_admin_types::tier::{
    AZURE, GCS, S3, SRV, TIER_CONFIG_VER, TierAzure, TierConfig, TierGCS, TierS3, TierSrv,
    TierType, UNSUPPORTED,
};
use s3lite_admin_types::trace::{
    ServiceTraceOpts, TRACE_ALL, TRACE_BATCH, TRACE_BATCH_EXPIRE, TRACE_BATCH_KEY_ROTATION,
    TRACE_BATCH_REPLICATION, TRACE_BOOTSTRAP, TRACE_DECOMMISSION, TRACE_HEALING, TRACE_ILM,
    TRACE_INTERNAL, TRACE_KMS, TRACE_OS, TRACE_REBALANCE, TRACE_REPLICATION_RESYNC, TRACE_S3,
    TRACE_SCANNER, TRACE_STORAGE, TraceCallStats, TraceInfo, TraceRequestInfo, TraceResponseInfo,
    TraceType,
};
use s3lite_config::consts::{IDENTITY_PLUGIN_SUB_SYS, NOTIFY_KAFKA_SUB_SYS, SUB_SYSTEMS, has_space, sanitize_value};
use base64::Engine as _;
use std::collections::HashMap;
use std::time::Duration;

fn json<T: serde::Serialize>(value: &T) -> String {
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
fn go_map_nil_empty_and_sorted() {
    let nil: GoMap<String, i32> = GoMap::default();
    let mut made: GoMap<String, i32> = GoMap::make();
    assert!(nil.is_nil() && !made.is_nil() && GoMap::<String, i32>::nil().is_nil());
    assert_eq!(json(&nil), "null");
    assert_eq!(json(&made), "{}");
    made.insert("b".into(), 2);
    made.insert("a".into(), 1);
    assert_eq!(json(&made), r#"{"a":1,"b":2}"#);
    assert!(serde_json::from_str::<GoMap<String, i32>>("null").unwrap().is_nil());
    assert_eq!(serde_json::from_str::<GoMap<String, i32>>(r#"{"a":1,"b":2}"#).unwrap(), made);
    assert_eq!(made.len(), 2);
    assert_eq!(made.get("a"), Some(&1));
    let from: GoMap<String, i32> = HashMap::from([("z".to_string(), 26)]).into();
    assert!(!from.is_nil());
    let collected: GoMap<String, i32> = [("k".to_string(), 1)].into_iter().collect();
    assert_eq!((&collected).into_iter().count(), 1);
    assert_eq!(collected.into_iter().collect::<Vec<_>>(), vec![("k".to_string(), 1)]);
    assert!(nil == GoMap::default());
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
fn trace_info_wire_shape_matches_go() {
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
    assert_eq!(LOG_MASK_ALL.string(), format!("{},application,fatal,warning,error,event,info", LOG_KIND_SRV.to_lowercase()));
    assert_eq!(LOG_MASK_ERROR.to_string(), "error");
    assert_eq!(LogMask(0).string(), "");
    assert!(LOG_MASK_ALL.includes(LOG_MASK_INFO) && !LOG_MASK_INFO.includes(LOG_MASK_ALL));
    assert_eq!(LOG_MASK_WARNING.mask(), 8);
    assert!(LogMask(0) == 0i32 && LogMask(0) == 0i64 && LogMask(2) == 2u64 && !(LogMask(2) == 3i32));
    let cases = [
        (LOG_KIND_SRV, LOG_MASK_SRV),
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
    for (token, n) in [(S3, "s3"), (AZURE, "azure"), (GCS, "gcs"), (SRV, "minio"), (UNSUPPORTED, "unsupported")] {
        assert_eq!(token.string(), n);
        assert_eq!(token.to_string(), n);
        assert_eq!(json(&token), format!("\"{n}\""));
        assert_eq!(serde_json::from_str::<TierType>(&json(&token)).unwrap(), token);
    }
    assert_eq!(TierType::default(), UNSUPPORTED);
    for alias in ["S3", "Azure", "GCS", "MinIO"] {
        assert_ne!(TierType::from_name(alias), UNSUPPORTED);
    }
    assert_eq!(TierType::from_name("tape"), UNSUPPORTED);
}

fn tier(tier_type: TierType, name: &str) -> TierConfig {
    let mut tier_config = TierConfig { version: TIER_CONFIG_VER.into(), type_: tier_type, name: name.into(), ..Default::default() };
    match tier_type {
        S3 => tier_config.s3 = Some(TierS3 { endpoint: "e-s3".into(), bucket: "b-s3".into(), prefix: "p-s3".into(), region: "r-s3".into(), secret_key: "sk".into(), ..Default::default() }),
        AZURE => tier_config.azure = Some(TierAzure { endpoint: "e-az".into(), bucket: "b-az".into(), prefix: "p-az".into(), region: "r-az".into(), account_key: "ak".into(), ..Default::default() }),
        GCS => tier_config.gcs = Some(TierGCS { endpoint: "e-gcs".into(), bucket: "b-gcs".into(), prefix: "p-gcs".into(), region: "r-gcs".into(), creds: "creds".into(), ..Default::default() }),
        _ => tier_config.srv = Some(TierSrv { endpoint: "e-srv".into(), bucket: "b-srv".into(), prefix: "p-srv".into(), region: "r-srv".into(), secret_key: "sk".into(), ..Default::default() }),
    }
    tier_config
}

#[test]
fn tier_config_accessors_pick_the_section_of_the_type() {
    for (token, text) in [(S3, "s3"), (AZURE, "az"), (GCS, "gcs"), (SRV, "srv")] {
        let tier_config = tier(token, "T1");
        assert_eq!(
            (tier_config.endpoint(), tier_config.bucket(), tier_config.prefix(), tier_config.region()),
            (format!("e-{text}"), format!("b-{text}"), format!("p-{text}"), format!("r-{text}"))
        );
        tier_config.ensure_valid().unwrap();
    }
    let none = TierConfig::default();
    assert_eq!((none.endpoint(), none.bucket(), none.prefix(), none.region()), (String::new(), String::new(), String::new(), String::new()));
    let hollow = TierConfig { type_: S3, ..tier(S3, "T") };
    assert_eq!(TierConfig { s3: None, ..hollow }.endpoint(), "");
}

#[test]
fn tier_config_validation_reports_the_sentinels() {
    let mut tier_config = tier(S3, "T");
    tier_config.version = "v0".into();
    assert!(tier_config.ensure_valid().unwrap_err().to_string().contains("version"));
    assert!(tier(S3, "").ensure_valid().unwrap_err().to_string().contains("name"));
    let mut hollow = tier(GCS, "T");
    hollow.gcs = None;
    assert!(hollow.ensure_valid().unwrap_err().to_string().contains("Invalid tier config"));
    let unsupported = TierConfig { version: TIER_CONFIG_VER.into(), name: "T".into(), ..Default::default() };
    assert!(unsupported.ensure_valid().unwrap_err().to_string().contains("Unsupported"));
}

#[test]
fn tier_config_clone_redacts_secrets() {
    for item in [S3, AZURE, GCS, SRV] {
        let tier_config = tier(item, "T").duplicate();
        let secret = match item {
            S3 => tier_config.s3.unwrap().secret_key,
            AZURE => tier_config.azure.unwrap().account_key,
            GCS => tier_config.gcs.unwrap().creds,
            _ => tier_config.srv.unwrap().secret_key,
        };
        assert_eq!(secret, "REDACTED");
    }
    let plain = TierConfig { version: "v1".into(), ..Default::default() }.duplicate();
    assert!(plain.s3.is_some() && plain.azure.is_some() && plain.gcs.is_some() && plain.srv.is_some());
}

#[test]
fn tier_azure_and_gcs_helpers() {
    let mut az = TierAzure::default();
    assert!(!az.is_sp_enabled());
    az.sp_auth.client_id = "c".into();
    assert!(az.is_sp_enabled());
    let gcs = TierGCS { creds: "eyJhIjoxfQ==".into(), ..Default::default() };
    assert_eq!(gcs.get_credential_json().unwrap(), br#"{"a":1}"#);
    assert!(TierGCS { creds: "!!".into(), ..Default::default() }.get_credential_json().is_err());
}

#[test]
fn arn_parsing_and_formatting() {
    let arn = parse_arn("arn:minio:replication:us-east-1:uuid-1:dest").unwrap();
    assert_eq!((arn.type_.as_str(), arn.region.as_str(), arn.id.as_str(), arn.bucket.as_str()), ("replication", "us-east-1", "uuid-1", "dest"));
    assert!(arn.type_.is_valid() && !arn.empty());
    assert_eq!(arn.string(), "arn:minio:replication:us-east-1:uuid-1:dest");
    assert_eq!(arn.to_string(), arn.string());
    assert!(ARN::default().empty());
    for bad in ["arn:aws:replication:r:i:b", "arn:minio:replication:r:i", "arn:minio:replication:r::b", "arn:minio:replication:r:i:", "arn:minio:a:b:c:d:e"] {
        assert!(parse_arn(bad).is_err(), "{}", bad);
    }
    assert!(!ServiceType::from("other").is_valid());
}

#[test]
fn bucket_targets_clone_url_and_emptiness() {
    let mut bucket_target = BucketTarget { endpoint: "h:9000".into(), target_bucket: "tb".into(), secure: true, ..Default::default() };
    bucket_target.credentials.access_key = "ak".into();
    assert_eq!(bucket_target.url().scheme, "https");
    assert_eq!(BucketTarget { secure: false, ..bucket_target.clone() }.url().scheme, "http");
    assert_eq!(bucket_target.url().host, "h:9000");
    assert_eq!(bucket_target.string(), "h:9000 tb");
    assert_eq!(bucket_target.to_string(), "h:9000 tb");
    assert!(!bucket_target.empty());
    assert!(BucketTarget::default().empty());
    assert_eq!(bucket_target.duplicate(), bucket_target);
    assert!(BucketTargets::default().empty());
    assert!(BucketTargets { targets: vec![BucketTarget::default()] }.empty());
    assert!(!BucketTargets { targets: vec![BucketTarget::default(), bucket_target] }.empty());
    assert!(BucketTargets { targets: vec![BucketTarget::default(), BucketTarget::default()] }.empty());
    let nil: BucketTargets = serde_json::from_str(r#"{"targets":null}"#).unwrap();
    assert!(nil.targets.is_empty());
    let legacy: BucketTargets = serde_json::from_str(r#"{"Targets":[{"endpoint":"x"}]}"#).unwrap();
    assert_eq!(legacy.targets[0].endpoint, "x");
}

#[test]
fn target_update_operations_come_from_the_query() {
    let mut values = s3lite_urlkit::Values::new();
    assert!(get_target_update_ops(&values).is_empty());
    values.set("creds", "true");
    values.set("path", "true");
    values.set("sync", "false");
    assert_eq!(get_target_update_ops(&values), vec![CREDENTIALS_UPDATE_TYPE, PATH_UPDATE_TYPE]);
    assert_eq!(CREDENTIALS_UPDATE_TYPE.string(), "creds");
    assert_eq!(HEALTH_CHECK_DURATION_UPDATE_TYPE.to_string(), "healthcheck");
    assert_eq!(CONFIGURATION_UPDATE_TYPE.string(), "");
    assert_eq!((BANDWIDTH_LIMIT_UPDATE_TYPE.0, PROXY_UPDATE_TYPE.0, SYNC_UPDATE_TYPE.0), ("bandwidth", "proxy", "sync"));
}

#[test]
fn bucket_quota_validation() {
    assert!(BucketQuota::default().is_valid());
    assert!(!BucketQuota { quota: 1, ..Default::default() }.is_valid());
    assert!(BucketQuota { quota: 1, type_: HARD_QUOTA, ..Default::default() }.is_valid());
    assert!(HARD_QUOTA.is_valid() && !QuotaType::from("soft").is_valid());
}

#[test]
fn batch_job_types_intern_known_names() {
    for (n, token) in [("replicate", BATCH_JOB_REPLICATE), ("keyrotate", BATCH_JOB_KEY_ROTATE), ("expire", BATCH_JOB_EXPIRE), ("catalog", BATCH_JOB_CATALOG)] {
        assert_eq!(BatchJobType::from(n), token);
        assert_eq!(BatchJobType::from(&n.to_string()), token);
        assert_eq!(BatchJobType::from(n.to_string()), token);
        assert_eq!(token.string(), n);
        assert_eq!(token.as_str(), n);
        assert_eq!(token.to_string(), n);
        assert!(token == n && token == *n && token == n.to_string());
        assert_eq!(json(&token), format!("\"{n}\""));
        assert_eq!(serde_json::from_str::<BatchJobType>(&json(&token)).unwrap(), token);
    }
    assert_eq!(BatchJobType::default().as_str(), "");
    assert_eq!(BatchJobType::from("").as_str(), "");
    assert_eq!(BatchJobType::from("custom").as_str(), "custom");
    let parsed: ListBatchJobsResult = serde_json::from_str(r#"{"jobs":null}"#).unwrap();
    assert_eq!(json(&parsed), r#"{"jobs":null}"#);
}

#[test]
fn timings_are_measured_in_nanoseconds() {
    assert_eq!(TimeDurations::default().measure(), Timings::default());
    let mut time_durations = TimeDurations::from(vec![Duration::from_nanos(30), Duration::from_nanos(10)]);
    time_durations.extend([Duration::from_nanos(20), Duration::from_nanos(40)]);
    assert_eq!(time_durations.len(), 4);
    let measure = time_durations.measure();
    assert_eq!((measure.min, measure.max, measure.avg, measure.range), (10, 40, 25, 30));
    assert_eq!(json(&TimeDurations(vec![Duration::from_nanos(5)])), "[5]");
    let back: TimeDurations = serde_json::from_str("[5,-1]").unwrap();
    assert_eq!(back.0, vec![Duration::from_nanos(5), Duration::ZERO]);
    assert!(serde_json::from_str::<TimeDurations>("null").unwrap().is_empty());
    time_durations.clear();
    assert!(time_durations.is_empty());
}

#[test]
fn speedtest_stats_send_nil_servers_before_the_first_result() {
    assert!(json(&SpeedTestStats::default()).contains(r#""servers":null"#));
    let text: SpeedTestStats = serde_json::from_str(r#"{"servers":null}"#).unwrap();
    assert!(text.servers.is_empty());
    let text = SpeedTestStats { servers: vec![SpeedTestStatServer::default()], ..Default::default() };
    assert!(json(&text).contains(r#""servers":[{"#));
}

#[test]
fn proxy_metrics_add_and_convert() {
    let proxy_metric = ProxyMetric { put_tag_total: 1, get_tag_total: 2, rmv_tag_total: 3, get_total: 4, head_total: 5, put_tag_failed_total: 6, get_tag_failed_total: 7, rmv_tag_failed_total: 8, get_failed_total: 9, head_failed_total: 10 };
    let mut sum = proxy_metric.clone();
    sum.add(proxy_metric.clone());
    assert_eq!((sum.put_tag_total, sum.head_failed_total, sum.get_total), (2, 20, 8));
    let repl_proxy_metric = ReplProxyMetric::from(proxy_metric);
    assert_eq!((repl_proxy_metric.put_tag_total, repl_proxy_metric.get_tag_total, repl_proxy_metric.rmv_tag_total, repl_proxy_metric.get_total, repl_proxy_metric.head_total), (1, 2, 3, 4, 5));
    assert_eq!((repl_proxy_metric.put_tag_failed_total, repl_proxy_metric.get_tag_failed_total, repl_proxy_metric.rmv_tag_failed_total, repl_proxy_metric.get_failed_total, repl_proxy_metric.head_failed_total), (6, 7, 8, 9, 10));
    let mut acc = ReplProxyMetric::default();
    acc.add_entry(repl_proxy_metric.clone());
    acc.add_entry(repl_proxy_metric);
    assert_eq!((acc.put_tag_total, acc.head_failed_total), (2, 20));
}

#[test]
fn proxy_metric_wire_names_and_msgp_codec() {
    let proxy_metric = ProxyMetric { put_tag_total: 1, get_tag_total: 2, rmv_tag_total: 3, get_total: 4, head_total: 5, put_tag_failed_total: 6, get_tag_failed_total: 7, rmv_tag_failed_total: 8, get_failed_total: 9, head_failed_total: 10 };
    let value = serde_json::to_value(&proxy_metric).unwrap();
    assert_eq!(value["putTaggingProxyTotal"], 1);
    assert_eq!(value["headProxyFailed"], 10);
    // the short msgp names are accepted on input
    let short: ProxyMetric = serde_json::from_str(r#"{"ptc":1,"gtc":2,"rtc":3,"gc":4,"hc":5,"ptf":6,"gtf":7,"rtf":8,"gf":9,"hf":10}"#).unwrap();
    assert_eq!(short, proxy_metric);
    let packed = proxy_metric.marshal_msg(Vec::new()).unwrap();
    let mut back = ProxyMetric::default();
    assert!(back.unmarshal_msg(&packed).unwrap().is_empty());
    assert_eq!(back, proxy_metric);
    // unknown keys are skipped, truncated input is an error
    let mut with_extra = Vec::new();
    with_extra.extend_from_slice(&[0x82, 0xa3]);
    with_extra.extend_from_slice(b"zzz");
    with_extra.push(0x01);
    with_extra.extend_from_slice(&[0xa2]);
    with_extra.extend_from_slice(b"gc");
    with_extra.push(0x07);
    let mut other_proxy_metric = ProxyMetric::default();
    assert!(other_proxy_metric.unmarshal_msg(&with_extra).unwrap().is_empty());
    assert_eq!(other_proxy_metric.get_total, 7);
    assert!(ProxyMetric::default().unmarshal_msg(&packed[..packed.len() - 1]).is_err());
}

#[test]
fn trace_http_records_also_read_their_positional_form() {
    let request: TraceRequestInfo = serde_json::from_str(r#"["2024-01-01T00:00:00Z","HTTP/1.1","GET","/p","a=1",{"X-A":["v"]},"aGk=","10.0.0.1"]"#).unwrap();
    assert_eq!((request.method.as_str(), request.path.as_str(), request.raw_query.as_str(), request.client.as_str()), ("GET", "/p", "a=1", "10.0.0.1"));
    assert_eq!(request.body, b"hi");
    assert_eq!(request.headers.get("x-a").unwrap(), "v");
    let response: TraceResponseInfo = serde_json::from_str(r#"["2024-01-01T00:00:00Z",{"X-B":["w"]},"aGk=",404]"#).unwrap();
    assert_eq!((response.status_code, response.body), (404, b"hi".to_vec()));
    assert_eq!(serde_json::from_str::<TraceResponseInfo>("[]").unwrap(), TraceResponseInfo::default());
}

#[test]
fn trace_headers_travel_as_go_writes_them() {
    let mut header_map = http::HeaderMap::new();
    header_map.append("x-b", http::HeaderValue::from_static("1"));
    header_map.append("x-b", http::HeaderValue::from_static("2"));
    header_map.append("content-type", http::HeaderValue::from_static("text/plain"));
    let response = TraceResponseInfo { headers: header_map.clone(), ..Default::default() };
    let value = serde_json::to_value(&response).unwrap();
    assert_eq!(json(&value["headers"]), r#"{"Content-Type":["text/plain"],"X-B":["1","2"]}"#, "canonical keys, sorted");
    assert_eq!(serde_json::from_value::<TraceResponseInfo>(value).unwrap().headers, header_map);
    assert!(serde_json::to_value(TraceResponseInfo::default()).unwrap().get("headers").is_none(), "no headers, no key");
}
