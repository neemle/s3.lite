//! Remaining hand written helpers of the info, site replication, tier and trace families.
use s3lite_admin_types::*;
use std::collections::HashMap;
use std::time::Duration;

fn node_info<T: NodeInfo + Default>() -> (String, String, String) {
    let mut n = T::default();
    n.set_addr("host:9000");
    n.set_error("bad");
    let address = n.get_addr();
    (address.clone(), format!("{}", address.len()), String::new())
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
    c.set_error("boom");
    assert_eq!(c.error, "boom");
    let mut p = ProcInfo::default();
    p.set_error("oops");
    assert_eq!(p.node_common.error, "oops");
}

#[test]
fn backend_disks_merge_and_sum() {
    let a = BackendDisks(HashMap::from([("n1".to_string(), 2), ("n2".to_string(), 3)]));
    let mut b = BackendDisks::default();
    b.insert("n2".into(), 4);
    b.insert("n3".into(), 1);
    let m = a.merge(&b);
    assert_eq!((m["n1"], m["n2"], m["n3"]), (2, 7, 1));
    assert_eq!(m.sum(), 10);
    assert_eq!(BackendDisks::default().sum(), 0);
    assert_eq!(a.len(), 2);
}

#[test]
fn lock_entries_sort_oldest_first() {
    let entry = |t: &str| LockEntry { timestamp: serde_json::from_str(&format!("\"{t}\"")).unwrap(), resource: t.into(), ..Default::default() };
    let mut l = LockEntries(vec![entry("2024-03-01T00:00:00Z"), entry("2024-01-01T00:00:00Z"), entry("2024-02-01T00:00:00Z")]);
    l.sort();
    assert_eq!(l.iter().map(|e| e.resource.as_str()).collect::<Vec<_>>(), vec!["2024-01-01T00:00:00Z", "2024-02-01T00:00:00Z", "2024-03-01T00:00:00Z"]);
    l.push(entry("2024-04-01T00:00:00Z"));
    assert_eq!(l.len(), 4);
}

#[test]
fn kubernetes_environment_maps_are_written_sorted() {
    let mut s = ServerInfo::default();
    s.srv_env_vars = HashMap::from([("B".to_string(), "2".to_string()), ("A".to_string(), "1".to_string())]);
    let wire = serde_json::to_string(&s).unwrap();
    assert!(wire.find("\"A\"").unwrap() < wire.find("\"B\"").unwrap(), "{}", wire);
}

#[test]
fn site_replication_enums_and_stats() {
    assert!(SyncStatus::default().empty() && !SYNC_ENABLED.empty());
    for (n, e) in [("bucket", SR_BUCKET_ENTITY), ("user", SR_USER_ENTITY), ("policy", SR_POLICY_ENTITY), ("group", SR_GROUP_ENTITY), ("ilm-expiry-rule", SRILM_EXPIRY_RULE_ENTITY)] {
        assert_eq!(get_sr_entity_type(n), e);
    }
    assert_eq!(get_sr_entity_type("other"), SREntityType::default());
    let a = RStat { count: 1.5, bytes: 10 };
    assert_eq!(a.add_entry(RStat { count: 2.0, bytes: 5 }), RStat { count: 3.5, bytes: 15 });
}

#[test]
fn timed_error_stats_add_counts_per_error() {
    let mk = |c: f64, errs: &[(&str, i32)]| TimedErrStats {
        last_minute: RStat { count: c, bytes: 1 },
        last_hour: RStat { count: c, bytes: 2 },
        totals: RStat { count: c, bytes: 3 },
        err_counts: errs.iter().map(|(k, v)| (k.to_string(), *v)).collect(),
    };
    let sum = mk(1.0, &[("timeout", 1), ("eof", 2)]).add_entry(mk(2.0, &[("timeout", 5), ("reset", 1)]));
    assert_eq!((sum.last_minute.count, sum.last_hour.bytes, sum.totals.bytes), (3.0, 4, 6));
    assert_eq!((sum.err_counts["timeout"], sum.err_counts["eof"], sum.err_counts["reset"]), (6, 2, 1));
}

#[test]
fn tier_credentials_carry_base64_json() {
    let c: TierCreds = serde_json::from_str(r#"{"creds":"e30="}"#).unwrap();
    assert_eq!(c.creds_json, b"{}");
    assert!(serde_json::to_string(&c).unwrap().contains(r#""creds":"e30=""#));
    let nil: TierCreds = serde_json::from_str(r#"{"creds":null}"#).unwrap();
    assert!(nil.creds_json.is_empty());
    assert!(serde_json::from_str::<TierCreds>(r#"{"creds":"***"}"#).is_err());
}

#[test]
fn trace_threshold_parameter_is_parsed_like_a_go_duration() {
    let mut o = ServiceTraceOpts::default();
    o.parse_form(&|key| match key {
        "threshold" => "1500ms".to_string(),
        "s3" => "true".to_string(),
        _ => String::new(),
    })
    .unwrap();
    assert!(o.s3);
    assert_eq!(o.threshold, Duration::from_millis(1500));
    let mut none = ServiceTraceOpts::default();
    none.parse_form(&|_| String::new()).unwrap();
    assert_eq!(none.threshold, Duration::ZERO);
}
