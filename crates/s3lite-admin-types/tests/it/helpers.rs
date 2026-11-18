//! Hand written logic of the contract that is not plain serde: kernel versions, config constants, trace and log masks,
//! tier configuration, bucket targets and quotas, batch job types, GoMap and the speedtest timings.
use s3lite_admin_types::gomap::{null_if_empty_vec, vec_null_ok, GoMap};
use s3lite_admin_types::*;
use std::collections::HashMap;
use std::time::Duration;

fn json<T: serde::Serialize>(v: &T) -> String {
    serde_json::to_string(v).unwrap()
}

#[test]
fn kernel_versions_pack_major_minor_patch() {
    use s3lite_admin_types::kernel::*;
    assert_eq!(VersionFromRelease("5.15.0-91-generic"), (5 << 16) | (15 << 8));
    assert_eq!(VersionFromRelease("6.1.2"), (6 << 16) | (1 << 8) | 2);
    assert_eq!(VersionFromRelease("6"), 6 << 16);
    assert_eq!(VersionFromRelease("999.1.1"), (255 << 16) | (1 << 8) | 1);
    assert_eq!(VersionFromRelease("generic"), 0);
    assert_eq!(VersionFromRelease(""), 0);
    {
        assert!(CurrentKernelVersion() > 0);
        assert!(OldKernelVersion("255.0.0"));
        assert!(!OldKernelVersion("0.0.1"));
        assert!(!OldKernelVersion("nonsense"));
    }
}

#[test]
fn config_value_helpers() {
    assert_eq!(SanitizeValue("  \"quoted\"  "), "quoted");
    assert_eq!(SanitizeValue("'single'"), "single");
    assert_eq!(SanitizeValue("plain"), "plain");
    assert_eq!(SanitizeValue("\"'both'\""), "both");
    assert!(HasSpace("a b"));
    assert!(HasSpace("a\tb"));
    assert!(!HasSpace("ab"));
    assert!(SubSystems.Contains(NotifyKafkaSubSys));
    assert!(SubSystems.Contains(IdentityPluginSubSys));
    assert!(!SubSystems.Contains("nothing"));
    assert!(ValidIDPConfigTypes.Contains(OpenidIDPCfg));
    assert!(ValidIDPConfigTypes.Contains(LDAPIDPCfg));
    assert!(!ValidIDPConfigTypes.Contains("saml"));
}

#[test]
fn config_history_entry_formats_its_time() {
    let e: ConfigHistoryEntry = serde_json::from_str(r#"{"restoreId":"r1","createTime":"2024-05-06T07:08:09Z","data":"d"}"#).unwrap();
    assert_eq!((e.RestoreID.as_str(), e.Data.as_str()), ("r1", "d"));
    assert_eq!(e.CreateTimeString(), "2024-05-06T07:08:09+00:00");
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
        #[serde(serialize_with = "null_if_empty_vec", deserialize_with = "vec_null_ok")]
        v: Vec<u8>,
    }
    assert_eq!(json(&Holder::default()), r#"{"v":null}"#);
    assert_eq!(json(&Holder { v: vec![1] }), r#"{"v":[1]}"#);
    assert_eq!(serde_json::from_str::<Holder>(r#"{"v":null}"#).unwrap(), Holder::default());
    assert_eq!(serde_json::from_str::<Holder>(r#"{"v":[2]}"#).unwrap().v, vec![2]);
}

#[test]
fn trace_types_are_a_bit_mask() {
    let mut t = TraceType::default();
    t.SetIf(false, TraceS3);
    assert_eq!(t.Mask(), 0);
    t.SetIf(true, TraceS3);
    t.Merge(TraceOS);
    t |= TraceKMS;
    assert!(t.Contains(TraceS3 | TraceOS) && t.Overlaps(TraceKMS) && !t.Contains(TraceILM) && !t.Overlaps(TraceILM));
    assert!(!t.SingleType() && TraceS3.SingleType() && !TraceType(0).SingleType());
    assert_eq!((t & TraceOS), TraceOS);
    assert_eq!((!TraceAll).0 & TraceAll.0, 0);
    assert_eq!(TraceBatch, TraceBatchReplication | TraceBatchKeyRotation | TraceBatchExpire);
    let mut m = TraceType::default();
    m.FromUint64(5);
    assert_eq!(m, TraceOS | TraceS3);
    assert_eq!(TraceInfo { TraceType: TraceS3, ..Default::default() }.Mask(), TraceS3.0);
    use s3lite_kernel::domain::kernel::pubsub::Maskable;
    assert_eq!(Maskable::Mask(&TraceStorage), 2);
    assert_eq!(Maskable::Mask(&TraceInfo { TraceType: TraceILM, ..Default::default() }), TraceILM.0);
}

#[test]
fn trace_type_names() {
    let all = [
        (TraceOS, "os"),
        (TraceStorage, "storage"),
        (TraceS3, "s3"),
        (TraceInternal, "internal"),
        (TraceScanner, "scanner"),
        (TraceDecommission, "decommission"),
        (TraceHealing, "healing"),
        (TraceBatchReplication, "batch-replication"),
        (TraceBatchKeyRotation, "batch-keyrotation"),
        (TraceBatchExpire, "batch-expire"),
        (TraceRebalance, "rebalance"),
        (TraceReplicationResync, "replication-resync"),
        (TraceBootstrap, "bootstrap"),
        (TraceILM, "ilm"),
        (TraceKMS, "kms"),
    ];
    for (t, name) in all {
        assert_eq!(t.String(), name);
        assert_eq!(t.to_string(), name);
    }
    assert_eq!(TraceAll.String(), "");
    assert_eq!(TraceAll.0, (1 << 16) - 1);
}

#[test]
fn trace_options_map_to_types_and_query_parameters() {
    let opts = ServiceTraceOpts {
        S3: true,
        Internal: true,
        Storage: true,
        OS: true,
        Scanner: true,
        Decommission: true,
        Healing: true,
        BatchReplication: true,
        BatchKeyRotation: true,
        BatchExpire: true,
        Rebalance: true,
        ReplicationResync: true,
        Bootstrap: true,
        ILM: true,
        KMS: true,
        OnlyErrors: true,
        Threshold: Duration::from_millis(1500),
    };
    assert_eq!(opts.TraceTypes().0, TraceAll.0 & !(1 << 13), "bit 13 (the removed FTP trace) is reserved");
    let mut legacy_ftp = ServiceTraceOpts::default();
    legacy_ftp.ParseParams(&{
        let mut form = s3lite_urlkit::Values::new();
        form.Set("ftp", "true");
        form
    }).unwrap();
    assert_eq!(legacy_ftp, ServiceTraceOpts::default(), "the ftp query parameter is ignored");
    assert_eq!(ServiceTraceOpts::default().TraceTypes(), TraceType(0));
    let mut q = s3lite_urlkit::Values::new();
    opts.AddParams(&mut q);
    assert_eq!(q.Get("threshold"), "1500000000ns");
    assert_eq!(q.Get("batch-keyrotation"), "true");
    let mut none = s3lite_urlkit::Values::new();
    ServiceTraceOpts::default().AddParams(&mut none);
    assert_eq!((none.Get("s3"), none.Get("threshold")), ("false".to_string(), String::new()));
    let mut back = ServiceTraceOpts::default();
    back.ParseParams(&q).unwrap();
    assert_eq!(back, opts);
    let mut bogus = s3lite_urlkit::Values::new();
    bogus.Set("threshold", "bogus");
    assert!(ServiceTraceOpts::default().ParseParams(&bogus).is_err());
}

#[test]
fn trace_info_wire_shape_matches_go() {
    let ti = TraceInfo { TraceType: TraceS3, NodeName: "n".into(), Duration: Duration::from_nanos(7), Bytes: 3, Custom: HashMap::from([("b".into(), "2".into()), ("a".into(), "1".into())]), ..Default::default() };
    let v: serde_json::Value = serde_json::to_value(&ti).unwrap();
    assert_eq!((v["type"].as_u64(), v["dur"].as_i64(), v["bytes"].as_i64()), (Some(4), Some(7), Some(3)));
    assert_eq!(json(&v["custom"]), r#"{"a":"1","b":"2"}"#);
    assert!(v.get("msg").is_none() && v.get("http").is_none());
    let back: TraceInfo = serde_json::from_value(v).unwrap();
    assert_eq!(back, ti);
    let neg: TraceCallStats = serde_json::from_str(r#"{"latency":-5}"#).unwrap();
    assert_eq!(neg.Latency, Duration::ZERO);
    let nil_custom: TraceInfo = serde_json::from_str(r#"{"custom":null}"#).unwrap();
    assert!(nil_custom.Custom.is_empty());
    let body = TraceRequestInfo { Body: b"hi".to_vec(), ..Default::default() };
    assert!(json(&body).contains(r#""body":"aGk=""#));
    assert!(serde_json::from_str::<TraceRequestInfo>(r#"{"body":null}"#).unwrap().Body.is_empty());
    assert!(serde_json::from_str::<TraceRequestInfo>(r#"{"body":"***"}"#).is_err());
}

#[test]
fn log_masks_and_kinds() {
    assert_eq!(LogMaskAll.String(), format!("{},application,fatal,warning,error,event,info", LogKindSrv.to_lowercase()));
    assert_eq!(LogMaskError.to_string(), "error");
    assert_eq!(LogMask(0).String(), "");
    assert!(LogMaskAll.Contains(LogMaskInfo) && !LogMaskInfo.Contains(LogMaskAll));
    assert_eq!(LogMaskWarning.Mask(), 8);
    assert!(LogMask(0) == 0i32 && LogMask(0) == 0i64 && LogMask(2) == 2u64 && !(LogMask(2) == 3i32));
    let cases = [
        (LogKindSrv, LogMaskSrv),
        (LogKindApplication, LogMaskApplication),
        (LogKindFatal, LogMaskFatal),
        (LogKindWarning, LogMaskWarning),
        (LogKindError, LogMaskError),
        (LogKindEvent, LogMaskEvent),
        (LogKindInfo, LogMaskInfo),
        (LogKindAll, LogMaskAll),
        ("other", LogMaskAll),
    ];
    for (k, m) in cases {
        assert_eq!(LogKind::from(k).LogMask(), m, "{k}");
    }
    assert_eq!(LogKind::from(String::from("X")).String(), "X");
    use s3lite_kernel::domain::kernel::pubsub::Maskable;
    assert_eq!(Maskable::Mask(&LogMaskInfo), 64);
}

#[test]
fn console_log_entries_filter_by_node_and_level() {
    use s3lite_admin_types::logger::log::{Entry, Info};
    let mut info = Info::default();
    info.Entry.Level = LogKindError.to_string();
    info.NodeName = "Node1".into();
    assert_eq!(info.Mask(), LogMaskError.0);
    assert!(info.SendLog("", LogMaskAll));
    assert!(!info.SendLog("node1", LogMaskAll)); // zero time: not a real entry of that node
    info.Entry.Time = serde_json::from_str("\"2024-01-01T00:00:00Z\"").unwrap();
    assert!(info.SendLog("node1", LogMaskAll));
    assert!(!info.SendLog("node2", LogMaskAll));
    assert!(!info.SendLog("", LogMaskInfo));
    use s3lite_kernel::domain::kernel::pubsub::Maskable;
    assert_eq!(Maskable::Mask(&info), LogMaskError.0);
    let e = Entry::default();
    assert_eq!(json(&e).contains("\"level\""), true);
}

#[test]
fn tier_type_names_roundtrip() {
    for (t, n) in [(S3, "s3"), (Azure, "azure"), (GCS, "gcs"), (Srv, "minio"), (Unsupported, "unsupported")] {
        assert_eq!(t.String(), n);
        assert_eq!(t.to_string(), n);
        assert_eq!(json(&t), format!("\"{n}\""));
        assert_eq!(serde_json::from_str::<TierType>(&json(&t)).unwrap(), t);
    }
    assert_eq!(TierType::default(), Unsupported);
    for alias in ["S3", "Azure", "GCS", "MinIO"] {
        assert_ne!(TierType::from_name(alias), Unsupported);
    }
    assert_eq!(TierType::from_name("tape"), Unsupported);
}

fn tier(t: TierType, name: &str) -> TierConfig {
    let mut c = TierConfig { Version: TierConfigVer.into(), Type: t, Name: name.into(), ..Default::default() };
    match t {
        S3 => c.S3 = Some(TierS3 { Endpoint: "e-s3".into(), Bucket: "b-s3".into(), Prefix: "p-s3".into(), Region: "r-s3".into(), SecretKey: "sk".into(), ..Default::default() }),
        Azure => c.Azure = Some(TierAzure { Endpoint: "e-az".into(), Bucket: "b-az".into(), Prefix: "p-az".into(), Region: "r-az".into(), AccountKey: "ak".into(), ..Default::default() }),
        GCS => c.GCS = Some(TierGCS { Endpoint: "e-gcs".into(), Bucket: "b-gcs".into(), Prefix: "p-gcs".into(), Region: "r-gcs".into(), Creds: "creds".into(), ..Default::default() }),
        _ => c.Srv = Some(TierSrv { Endpoint: "e-srv".into(), Bucket: "b-srv".into(), Prefix: "p-srv".into(), Region: "r-srv".into(), SecretKey: "sk".into(), ..Default::default() }),
    }
    c
}

#[test]
fn tier_config_accessors_pick_the_section_of_the_type() {
    for (t, s) in [(S3, "s3"), (Azure, "az"), (GCS, "gcs"), (Srv, "srv")] {
        let c = tier(t, "T1");
        assert_eq!(
            (c.Endpoint(), c.Bucket(), c.Prefix(), c.Region()),
            (format!("e-{s}"), format!("b-{s}"), format!("p-{s}"), format!("r-{s}"))
        );
        c.Validate().unwrap();
    }
    let none = TierConfig::default();
    assert_eq!((none.Endpoint(), none.Bucket(), none.Prefix(), none.Region()), (String::new(), String::new(), String::new(), String::new()));
    let hollow = TierConfig { Type: S3, ..tier(S3, "T") };
    assert_eq!(TierConfig { S3: None, ..hollow }.Endpoint(), "");
}

#[test]
fn tier_config_validation_reports_the_sentinels() {
    let mut c = tier(S3, "T");
    c.Version = "v0".into();
    assert!(c.Validate().unwrap_err().to_string().contains("version"));
    assert!(tier(S3, "").Validate().unwrap_err().to_string().contains("name"));
    let mut hollow = tier(GCS, "T");
    hollow.GCS = None;
    assert!(hollow.Validate().unwrap_err().to_string().contains("Invalid tier config"));
    let unsupported = TierConfig { Version: TierConfigVer.into(), Name: "T".into(), ..Default::default() };
    assert!(unsupported.Validate().unwrap_err().to_string().contains("Unsupported"));
}

#[test]
fn tier_config_clone_redacts_secrets() {
    for t in [S3, Azure, GCS, Srv] {
        let c = tier(t, "T").Clone();
        let secret = match t {
            S3 => c.S3.unwrap().SecretKey,
            Azure => c.Azure.unwrap().AccountKey,
            GCS => c.GCS.unwrap().Creds,
            _ => c.Srv.unwrap().SecretKey,
        };
        assert_eq!(secret, "REDACTED");
    }
    let plain = TierConfig { Version: "v1".into(), ..Default::default() }.Clone();
    assert!(plain.S3.is_some() && plain.Azure.is_some() && plain.GCS.is_some() && plain.Srv.is_some());
}

#[test]
fn tier_azure_and_gcs_helpers() {
    let mut az = TierAzure::default();
    assert!(!az.IsSPEnabled());
    az.SPAuth.ClientID = "c".into();
    assert!(az.IsSPEnabled());
    let gcs = TierGCS { Creds: "eyJhIjoxfQ==".into(), ..Default::default() };
    assert_eq!(gcs.GetCredentialJSON().unwrap(), br#"{"a":1}"#);
    assert!(TierGCS { Creds: "!!".into(), ..Default::default() }.GetCredentialJSON().is_err());
}

#[test]
fn arn_parsing_and_formatting() {
    let a = ParseARN("arn:minio:replication:us-east-1:uuid-1:dest").unwrap();
    assert_eq!((a.Type.as_str(), a.Region.as_str(), a.ID.as_str(), a.Bucket.as_str()), ("replication", "us-east-1", "uuid-1", "dest"));
    assert!(a.Type.IsValid() && !a.Empty());
    assert_eq!(a.String(), "arn:minio:replication:us-east-1:uuid-1:dest");
    assert_eq!(a.to_string(), a.String());
    assert!(ARN::default().Empty());
    for bad in ["arn:aws:replication:r:i:b", "arn:minio:replication:r:i", "arn:minio:replication:r::b", "arn:minio:replication:r:i:", "arn:minio:a:b:c:d:e"] {
        assert!(ParseARN(bad).is_err(), "{}", bad);
    }
    assert!(!ServiceType::from("other").IsValid());
}

#[test]
fn bucket_targets_clone_url_and_emptiness() {
    let mut t = BucketTarget { Endpoint: "h:9000".into(), TargetBucket: "tb".into(), Secure: true, ..Default::default() };
    t.Credentials.AccessKey = "ak".into();
    assert_eq!(t.URL().Scheme, "https");
    assert_eq!(BucketTarget { Secure: false, ..t.clone() }.URL().Scheme, "http");
    assert_eq!(t.URL().Host, "h:9000");
    assert_eq!(t.String(), "h:9000 tb");
    assert_eq!(t.to_string(), "h:9000 tb");
    assert!(!t.Empty());
    assert!(BucketTarget::default().Empty());
    assert_eq!(t.Clone(), t);
    assert!(BucketTargets::default().Empty());
    assert!(BucketTargets { Targets: vec![BucketTarget::default()] }.Empty());
    assert!(!BucketTargets { Targets: vec![BucketTarget::default(), t] }.Empty());
    assert!(BucketTargets { Targets: vec![BucketTarget::default(), BucketTarget::default()] }.Empty());
    let nil: BucketTargets = serde_json::from_str(r#"{"targets":null}"#).unwrap();
    assert!(nil.Targets.is_empty());
    let legacy: BucketTargets = serde_json::from_str(r#"{"Targets":[{"endpoint":"x"}]}"#).unwrap();
    assert_eq!(legacy.Targets[0].Endpoint, "x");
}

#[test]
fn target_update_operations_come_from_the_query() {
    let mut q = s3lite_urlkit::Values::new();
    assert!(GetTargetUpdateOps(&q).is_empty());
    q.Set("creds", "true");
    q.Set("path", "true");
    q.Set("sync", "false");
    assert_eq!(GetTargetUpdateOps(&q), vec![CredentialsUpdateType, PathUpdateType]);
    assert_eq!(CredentialsUpdateType.String(), "creds");
    assert_eq!(HealthCheckDurationUpdateType.to_string(), "healthcheck");
    assert_eq!(ConfigurationUpdateType.String(), "");
    assert_eq!((BandwidthLimitUpdateType.0, ProxyUpdateType.0, SyncUpdateType.0), ("bandwidth", "proxy", "sync"));
}

#[test]
fn bucket_quota_validation() {
    assert!(BucketQuota::default().IsValid());
    assert!(!BucketQuota { Quota: 1, ..Default::default() }.IsValid());
    assert!(BucketQuota { Quota: 1, Type: HardQuota, ..Default::default() }.IsValid());
    assert!(HardQuota.IsValid() && !QuotaType::from("soft").IsValid());
}

#[test]
fn batch_job_types_intern_known_names() {
    for (n, t) in [("replicate", BatchJobReplicate), ("keyrotate", BatchJobKeyRotate), ("expire", BatchJobExpire), ("catalog", BatchJobCatalog)] {
        assert_eq!(BatchJobType::from(n), t);
        assert_eq!(BatchJobType::from(&n.to_string()), t);
        assert_eq!(BatchJobType::from(n.to_string()), t);
        assert_eq!(t.String(), n);
        assert_eq!(t.as_str(), n);
        assert_eq!(t.to_string(), n);
        assert!(t == n && t == *n && t == n.to_string());
        assert_eq!(json(&t), format!("\"{n}\""));
        assert_eq!(serde_json::from_str::<BatchJobType>(&json(&t)).unwrap(), t);
    }
    assert_eq!(BatchJobType::default().as_str(), "");
    assert_eq!(BatchJobType::from("").as_str(), "");
    assert_eq!(BatchJobType::from("custom").as_str(), "custom");
    assert!(SupportedJobTypes.contains(&BatchJobExpire));
    let r: ListBatchJobsResult = serde_json::from_str(r#"{"jobs":null}"#).unwrap();
    assert_eq!(json(&r), r#"{"jobs":null}"#);
}

#[test]
fn timings_are_measured_in_nanoseconds() {
    assert_eq!(TimeDurations::default().Measure(), Timings::default());
    let mut d = TimeDurations::from(vec![Duration::from_nanos(30), Duration::from_nanos(10)]);
    d.extend([Duration::from_nanos(20), Duration::from_nanos(40)]);
    assert_eq!(d.len(), 4);
    let t = d.Measure();
    assert_eq!((t.Min, t.Max, t.Avg, t.Range), (10, 40, 25, 30));
    assert_eq!(json(&TimeDurations(vec![Duration::from_nanos(5)])), "[5]");
    let back: TimeDurations = serde_json::from_str("[5,-1]").unwrap();
    assert_eq!(back.0, vec![Duration::from_nanos(5), Duration::ZERO]);
    assert!(serde_json::from_str::<TimeDurations>("null").unwrap().is_empty());
    d.clear();
    assert!(d.is_empty());
}

#[test]
fn speedtest_stats_send_nil_servers_before_the_first_result() {
    assert!(json(&SpeedTestStats::default()).contains(r#""servers":null"#));
    let s: SpeedTestStats = serde_json::from_str(r#"{"servers":null}"#).unwrap();
    assert!(s.Servers.is_empty());
    let s = SpeedTestStats { Servers: vec![SpeedTestStatServer::default()], ..Default::default() };
    assert!(json(&s).contains(r#""servers":[{"#));
}

#[test]
fn proxy_metrics_add_and_convert() {
    let a = ProxyMetric { PutTagTotal: 1, GetTagTotal: 2, RmvTagTotal: 3, GetTotal: 4, HeadTotal: 5, PutTagFailedTotal: 6, GetTagFailedTotal: 7, RmvTagFailedTotal: 8, GetFailedTotal: 9, HeadFailedTotal: 10 };
    let mut sum = a.clone();
    sum.add(a.clone());
    assert_eq!((sum.PutTagTotal, sum.HeadFailedTotal, sum.GetTotal), (2, 20, 8));
    let r = ReplProxyMetric::from(a);
    assert_eq!((r.PutTagTotal, r.GetTagTotal, r.RmvTagTotal, r.GetTotal, r.HeadTotal), (1, 2, 3, 4, 5));
    assert_eq!((r.PutTagFailedTotal, r.GetTagFailedTotal, r.RmvTagFailedTotal, r.GetFailedTotal, r.HeadFailedTotal), (6, 7, 8, 9, 10));
    let mut acc = ReplProxyMetric::default();
    acc.Add(r.clone());
    acc.Add(r);
    assert_eq!((acc.PutTagTotal, acc.HeadFailedTotal), (2, 20));
}

#[test]
fn proxy_metric_wire_names_and_msgp_codec() {
    let a = ProxyMetric { PutTagTotal: 1, GetTagTotal: 2, RmvTagTotal: 3, GetTotal: 4, HeadTotal: 5, PutTagFailedTotal: 6, GetTagFailedTotal: 7, RmvTagFailedTotal: 8, GetFailedTotal: 9, HeadFailedTotal: 10 };
    let v = serde_json::to_value(&a).unwrap();
    assert_eq!(v["putTaggingProxyTotal"], 1);
    assert_eq!(v["headProxyFailed"], 10);
    // the short msgp names are accepted on input
    let short: ProxyMetric = serde_json::from_str(r#"{"ptc":1,"gtc":2,"rtc":3,"gc":4,"hc":5,"ptf":6,"gtf":7,"rtf":8,"gf":9,"hf":10}"#).unwrap();
    assert_eq!(short, a);
    let packed = a.MarshalMsg(Vec::new()).unwrap();
    let mut back = ProxyMetric::default();
    assert!(back.UnmarshalMsg(&packed).unwrap().is_empty());
    assert_eq!(back, a);
    // unknown keys are skipped, truncated input is an error
    let mut with_extra = Vec::new();
    with_extra.extend_from_slice(&[0x82, 0xa3]);
    with_extra.extend_from_slice(b"zzz");
    with_extra.push(0x01);
    with_extra.extend_from_slice(&[0xa2]);
    with_extra.extend_from_slice(b"gc");
    with_extra.push(0x07);
    let mut p = ProxyMetric::default();
    assert!(p.UnmarshalMsg(&with_extra).unwrap().is_empty());
    assert_eq!(p.GetTotal, 7);
    assert!(ProxyMetric::default().UnmarshalMsg(&packed[..packed.len() - 1]).is_err());
}

#[test]
fn trace_http_records_also_read_their_positional_form() {
    let req: TraceRequestInfo = serde_json::from_str(r#"["2024-01-01T00:00:00Z","HTTP/1.1","GET","/p","a=1",{"X-A":["v"]},"aGk=","10.0.0.1"]"#).unwrap();
    assert_eq!((req.Method.as_str(), req.Path.as_str(), req.RawQuery.as_str(), req.Client.as_str()), ("GET", "/p", "a=1", "10.0.0.1"));
    assert_eq!(req.Body, b"hi");
    assert_eq!(req.Headers.get("x-a").unwrap(), "v");
    let resp: TraceResponseInfo = serde_json::from_str(r#"["2024-01-01T00:00:00Z",{"X-B":["w"]},"aGk=",404]"#).unwrap();
    assert_eq!((resp.StatusCode, resp.Body), (404, b"hi".to_vec()));
    assert_eq!(serde_json::from_str::<TraceResponseInfo>("[]").unwrap(), TraceResponseInfo::default());
}

#[test]
fn trace_headers_travel_as_go_writes_them() {
    let mut h = http::HeaderMap::new();
    h.append("x-b", http::HeaderValue::from_static("1"));
    h.append("x-b", http::HeaderValue::from_static("2"));
    h.append("content-type", http::HeaderValue::from_static("text/plain"));
    let resp = TraceResponseInfo { Headers: h.clone(), ..Default::default() };
    let v = serde_json::to_value(&resp).unwrap();
    assert_eq!(json(&v["headers"]), r#"{"Content-Type":["text/plain"],"X-B":["1","2"]}"#, "canonical keys, sorted");
    assert_eq!(serde_json::from_value::<TraceResponseInfo>(v).unwrap().Headers, h);
    assert!(serde_json::to_value(TraceResponseInfo::default()).unwrap().get("headers").is_none(), "no headers, no key");
}
