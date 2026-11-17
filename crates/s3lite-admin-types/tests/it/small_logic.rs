//! Remaining hand written helpers of the info, site replication, tier and trace families.
use s3lite_gostd::vendor::net_http::Request;
use s3lite_admin_types::*;
use std::collections::HashMap;
use std::time::Duration;

fn node_info<T: NodeInfo + Default>() -> (String, String, String) {
    let mut n = T::default();
    n.SetAddr("host:9000");
    n.SetError("bad");
    let addr = n.GetAddr();
    (addr.clone(), format!("{}", addr.len()), String::new())
}

#[test]
fn node_info_accessors_of_every_collector_result() {
    assert_eq!(node_info::<NodeCommon>().0, "host:9000");
    assert_eq!(node_info::<SysErrors>().0, "host:9000");
    assert_eq!(node_info::<SysServices>().0, "host:9000");
    assert_eq!(node_info::<SysConfig>().0, "host:9000");
    assert_eq!(node_info::<CPUs>().0, "host:9000");
    assert_eq!(node_info::<Partitions>().0, "host:9000");
    assert_eq!(node_info::<OSInfo>().0, "host:9000");
    assert_eq!(node_info::<MemInfo>().0, "host:9000");
    assert_eq!(node_info::<ProcInfo>().0, "host:9000");
    assert_eq!(node_info::<NetInfo>().0, "host:9000");
    let mut c = NodeCommon::default();
    c.SetError("boom");
    assert_eq!(c.Error, "boom");
    let mut p = ProcInfo::default();
    p.SetError("oops");
    assert_eq!(p.NodeCommon.Error, "oops");
}

#[test]
fn backend_disks_merge_and_sum() {
    let a = BackendDisks(HashMap::from([("n1".to_string(), 2), ("n2".to_string(), 3)]));
    let mut b = BackendDisks::default();
    b.insert("n2".into(), 4);
    b.insert("n3".into(), 1);
    let m = a.Merge(&b);
    assert_eq!((m["n1"], m["n2"], m["n3"]), (2, 7, 1));
    assert_eq!(m.Sum(), 10);
    assert_eq!(BackendDisks::default().Sum(), 0);
    assert_eq!(a.len(), 2);
}

#[test]
fn lock_entries_sort_oldest_first() {
    let entry = |t: &str| LockEntry { Timestamp: serde_json::from_str(&format!("\"{t}\"")).unwrap(), Resource: t.into(), ..Default::default() };
    let mut l = LockEntries(vec![entry("2024-03-01T00:00:00Z"), entry("2024-01-01T00:00:00Z"), entry("2024-02-01T00:00:00Z")]);
    l.sort();
    assert_eq!(l.iter().map(|e| e.Resource.as_str()).collect::<Vec<_>>(), vec!["2024-01-01T00:00:00Z", "2024-02-01T00:00:00Z", "2024-03-01T00:00:00Z"]);
    l.push(entry("2024-04-01T00:00:00Z"));
    assert_eq!(l.len(), 4);
}

#[test]
fn info_message_reports_its_backend_type() {
    let mut m = InfoMessage::default();
    assert_eq!(m.BackendType(), backendType::default());
    m.Backend.Type = ErasureType;
    assert_eq!(m.BackendType(), ErasureType);
    assert!(HealthDataTypesMap.contains_key("sysconfig") && HealthDataTypesList.len() == HealthDataTypesMap.len());
}

#[test]
fn kubernetes_environment_maps_are_written_sorted() {
    let mut s = ServerInfo::default();
    s.SrvEnvVars = HashMap::from([("B".to_string(), "2".to_string()), ("A".to_string(), "1".to_string())]);
    let wire = serde_json::to_string(&s).unwrap();
    assert!(wire.find("\"A\"").unwrap() < wire.find("\"B\"").unwrap(), "{}", wire);
}

#[test]
fn site_replication_enums_and_stats() {
    assert!(SyncStatus::default().Empty() && !SyncEnabled.Empty());
    for (n, e) in [("bucket", SRBucketEntity), ("user", SRUserEntity), ("policy", SRPolicyEntity), ("group", SRGroupEntity), ("ilm-expiry-rule", SRILMExpiryRuleEntity)] {
        assert_eq!(GetSREntityType(n), e);
    }
    assert_eq!(GetSREntityType("other"), SREntityType::default());
    let a = RStat { Count: 1.5, Bytes: 10 };
    assert_eq!(a.Add(RStat { Count: 2.0, Bytes: 5 }), RStat { Count: 3.5, Bytes: 15 });
}

#[test]
fn timed_error_stats_add_counts_per_error() {
    let mk = |c: f64, errs: &[(&str, i32)]| TimedErrStats {
        LastMinute: RStat { Count: c, Bytes: 1 },
        LastHour: RStat { Count: c, Bytes: 2 },
        Totals: RStat { Count: c, Bytes: 3 },
        ErrCounts: errs.iter().map(|(k, v)| (k.to_string(), *v)).collect(),
    };
    let sum = mk(1.0, &[("timeout", 1), ("eof", 2)]).Add(mk(2.0, &[("timeout", 5), ("reset", 1)]));
    assert_eq!((sum.LastMinute.Count, sum.LastHour.Bytes, sum.Totals.Bytes), (3.0, 4, 6));
    assert_eq!((sum.ErrCounts["timeout"], sum.ErrCounts["eof"], sum.ErrCounts["reset"]), (6, 2, 1));
}

#[test]
fn tier_credentials_carry_base64_json() {
    let c: TierCreds = serde_json::from_str(r#"{"creds":"e30="}"#).unwrap();
    assert_eq!(c.CredsJSON, b"{}");
    assert!(serde_json::to_string(&c).unwrap().contains(r#""creds":"e30=""#));
    let nil: TierCreds = serde_json::from_str(r#"{"creds":null}"#).unwrap();
    assert!(nil.CredsJSON.is_empty());
    assert!(serde_json::from_str::<TierCreds>(r#"{"creds":"***"}"#).is_err());
}

#[test]
fn trace_threshold_parameter_is_parsed_like_a_go_duration() {
    let mut r = Request::default();
    r.Form.Set("threshold", "1500ms");
    r.Form.Set("s3", "true");
    let mut o = ServiceTraceOpts::default();
    o.ParseParams(&mut r).unwrap();
    assert!(o.S3);
    assert_eq!(o.Threshold, Duration::from_millis(1500));
    let mut none = ServiceTraceOpts::default();
    none.ParseParams(&mut Request::default()).unwrap();
    assert_eq!(none.Threshold, Duration::ZERO);
}
