//! Site replication admin JSON shapes against madmin v3.0.110 (DOS-83). tests/fixtures/reference_sr/cases.json is produced
//! (tests/fixtures/reference_sr/gen/main.go): what the real structs marshal to when a handler leaves a map nil (`null`) or makes
//! it (`{}`). `GET site-replication/status` printed `{}` for `ILMExpiryStats` where the reference prints `null`.
use s3lite_admin_types::nullable_map::WireMap;
use s3lite_admin_types::{
    PeerInfo, SRBucketStatsSummary, SRGroupStatsSummary, SRILMExpiryStatsSummary, SRInfo, SRMetric, SRMetricsSummary, SRPolicyStatsSummary,
    SRSiteSummary, SRStateInfo, SRStatusInfo, SRUserStatsSummary,
};

const FIXTURE: &str = include_str!("../fixtures/reference_sr/cases.json");

fn want(name: &str) -> String {
    let parsed: serde_json::Value = serde_json::from_str(FIXTURE).unwrap();
    parsed[name].as_str().unwrap_or_else(|| panic!("no case {name}")).to_string()
}

fn eq<T: serde::Serialize>(name: &str, value: &T) {
    assert_eq!(serde_json::to_string(value).unwrap(), want(name), "case {name}");
}

fn made_status() -> SRStatusInfo {
    SRStatusInfo {
        sites: WireMap::make(),
        stats_summary: WireMap::make(),
        bucket_stats: WireMap::make(),
        policy_stats: WireMap::make(),
        user_stats: WireMap::make(),
        group_stats: WireMap::make(),
        ilm_expiry_stats: WireMap::make(),
        ..Default::default()
    }
}

#[test]
fn status_info_nil_and_made_maps() {
    eq("status_zero", &SRStatusInfo::default());
    eq("status_made", &made_status());
    // the handler sends a nil ILMExpiryStats when no site replicates ILM expiry
    let mut sr_status_info = made_status();
    sr_status_info.ilm_expiry_stats = WireMap::nil();
    eq("status_nil_ilm", &sr_status_info);
}

#[test]
fn status_info_with_data() {
    // as in the reference fixture: only Sites, StatsSummary and BucketStats are made, the other maps
    // stay nil
    let mut sr_status_info = SRStatusInfo { enabled: true, max_buckets: 2, sites: WireMap::make(), stats_summary: WireMap::make(), bucket_stats: WireMap::make(), ..Default::default() };
    sr_status_info.sites.insert(
        "d1".into(),
        PeerInfo {
            endpoint: "http://a:9000".into(),
            name: "a".into(),
            deployment_id: "d1".into(),
            sync_state: s3lite_admin_types::SYNC_ENABLED,
            replicate_ilm_expiry: true,
            ..Default::default()
        },
    );
    sr_status_info.stats_summary.insert("d1".into(), SRSiteSummary { replicated_buckets: 1, total_buckets_count: 2, ..Default::default() });
    let state = SRBucketStatsSummary { deployment_id: "d1".into(), has_bucket: true, tag_mismatch: true, ..Default::default() };
    sr_status_info.bucket_stats.insert("b".into(), [("d1".to_string(), state)].into_iter().collect());
    sr_status_info.metrics = SRMetricsSummary { uptime: 9, ..Default::default() };
    sr_status_info.metrics.metrics.insert(
        "d1".into(),
        SRMetric { deployment_id: "d1".into(), endpoint: "http://a:9000".into(), online: true, replicated_size: 5, ..Default::default() },
    );
    eq("status_full", &sr_status_info);
}

#[test]
fn meta_info_nil_and_made_maps() {
    eq("info_zero", &SRInfo::default());
    let made = SRInfo {
        buckets: WireMap::make(),
        policies: WireMap::make(),
        user_policies: WireMap::make(),
        user_info_map: WireMap::make(),
        group_desc_map: WireMap::make(),
        group_policies: WireMap::make(),
        ilm_expiry_rules: WireMap::make(),
        ..Default::default()
    };
    eq("info_made", &made);
}

#[test]
fn summaries_have_the_api_version_key() {
    eq("metrics_zero", &SRMetricsSummary::default());
    eq("metric_zero", &SRMetric::default());
    eq("site_summary", &SRSiteSummary::default());
    eq("bucket_stats", &SRBucketStatsSummary::default());
    eq("policy_stats", &SRPolicyStatsSummary::default());
    eq("user_stats", &SRUserStatsSummary::default());
    eq("group_stats", &SRGroupStatsSummary::default());
    eq("ilm_stats", &SRILMExpiryStatsSummary::default());
    eq("state_info_zero", &SRStateInfo::default());
}

#[test]
fn reference_map_distinguishes_nil_from_empty_and_sorts_keys() {
    let nil: WireMap<String, i32> = WireMap::default();
    let mut made: WireMap<String, i32> = WireMap::make();
    assert_eq!(serde_json::to_string(&nil).unwrap(), "null");
    assert_eq!(serde_json::to_string(&made).unwrap(), "{}");
    made.insert("b".into(), 2);
    made.insert("a".into(), 1);
    assert_eq!(serde_json::to_string(&made).unwrap(), r#"{"a":1,"b":2}"#);
    assert!(serde_json::from_str::<WireMap<String, i32>>("null").unwrap().is_nil());
    assert!(!serde_json::from_str::<WireMap<String, i32>>("{}").unwrap().is_nil());
}

// Live smoke: a remove-all request sends the reference's nil []string as `null`; the decode answered
// InternalError ("invalid type: null, expected a sequence").
#[test]
fn remove_request_accepts_a_nil_site_list() {
    let parsed: s3lite_admin_types::SRRemoveReq = serde_json::from_str(r#"{"requestingDepID":"","sites":null,"all":true}"#).unwrap();
    assert!(parsed.remove_all && parsed.site_names.is_empty());
    let parsed: s3lite_admin_types::SRRemoveReq = serde_json::from_str(r#"{"requestingDepID":"d","sites":["a","b"],"all":false}"#).unwrap();
    assert_eq!(parsed.site_names, ["a", "b"]);
}
