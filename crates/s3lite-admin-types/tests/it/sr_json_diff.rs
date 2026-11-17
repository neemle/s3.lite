//! Site replication admin JSON shapes against madmin-go v3.0.110 (DOS-83). tests/fixtures/go_sr/cases.json is produced by
//! scripts/gen_go_sr.sh (tests/fixtures/go_sr/gen/main.go): what the real structs marshal to when a handler leaves a
//! map nil (`null`) or makes it (`{}`). `GET site-replication/status` printed `{}` for `ILMExpiryStats` where Go prints `null`.
use s3lite_admin_types::gomap::GoMap;
use s3lite_admin_types::{
    PeerInfo, SRBucketStatsSummary, SRGroupStatsSummary, SRILMExpiryStatsSummary, SRInfo, SRMetric, SRMetricsSummary, SRPolicyStatsSummary,
    SRSiteSummary, SRStateInfo, SRStatusInfo, SRUserStatsSummary,
};

const FIXTURE: &str = include_str!("../fixtures/go_sr/cases.json");

fn want(name: &str) -> String {
    let v: serde_json::Value = serde_json::from_str(FIXTURE).unwrap();
    v[name].as_str().unwrap_or_else(|| panic!("no case {name}")).to_string()
}

fn eq<T: serde::Serialize>(name: &str, v: &T) {
    assert_eq!(serde_json::to_string(v).unwrap(), want(name), "case {name}");
}

fn madeStatus() -> SRStatusInfo {
    SRStatusInfo {
        Sites: GoMap::make(),
        StatsSummary: GoMap::make(),
        BucketStats: GoMap::make(),
        PolicyStats: GoMap::make(),
        UserStats: GoMap::make(),
        GroupStats: GoMap::make(),
        ILMExpiryStats: GoMap::make(),
        ..Default::default()
    }
}

#[test]
fn status_info_nil_and_made_maps() {
    eq("status_zero", &SRStatusInfo::default());
    eq("status_made", &madeStatus());
    // the handler sends a nil ILMExpiryStats when no site replicates ILM expiry
    let mut s = madeStatus();
    s.ILMExpiryStats = GoMap::nil();
    eq("status_nil_ilm", &s);
}

#[test]
fn status_info_with_data() {
    // as in the Go fixture: only Sites, StatsSummary and BucketStats are made, the other maps stay nil
    let mut s = SRStatusInfo { Enabled: true, MaxBuckets: 2, Sites: GoMap::make(), StatsSummary: GoMap::make(), BucketStats: GoMap::make(), ..Default::default() };
    s.Sites.insert(
        "d1".into(),
        PeerInfo {
            Endpoint: "http://a:9000".into(),
            Name: "a".into(),
            DeploymentID: "d1".into(),
            SyncState: s3lite_admin_types::SyncEnabled,
            ReplicateILMExpiry: true,
            ..Default::default()
        },
    );
    s.StatsSummary.insert("d1".into(), SRSiteSummary { ReplicatedBuckets: 1, TotalBucketsCount: 2, ..Default::default() });
    let st = SRBucketStatsSummary { DeploymentID: "d1".into(), HasBucket: true, TagMismatch: true, ..Default::default() };
    s.BucketStats.insert("b".into(), [("d1".to_string(), st)].into_iter().collect());
    s.Metrics = SRMetricsSummary { Uptime: 9, ..Default::default() };
    s.Metrics.Metrics.insert(
        "d1".into(),
        SRMetric { DeploymentID: "d1".into(), Endpoint: "http://a:9000".into(), Online: true, ReplicatedSize: 5, ..Default::default() },
    );
    eq("status_full", &s);
}

#[test]
fn meta_info_nil_and_made_maps() {
    eq("info_zero", &SRInfo::default());
    let made = SRInfo {
        Buckets: GoMap::make(),
        Policies: GoMap::make(),
        UserPolicies: GoMap::make(),
        UserInfoMap: GoMap::make(),
        GroupDescMap: GoMap::make(),
        GroupPolicies: GoMap::make(),
        ILMExpiryRules: GoMap::make(),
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
fn go_map_distinguishes_nil_from_empty_and_sorts_keys() {
    let nil: GoMap<String, i32> = GoMap::default();
    let mut made: GoMap<String, i32> = GoMap::make();
    assert_eq!(serde_json::to_string(&nil).unwrap(), "null");
    assert_eq!(serde_json::to_string(&made).unwrap(), "{}");
    made.insert("b".into(), 2);
    made.insert("a".into(), 1);
    assert_eq!(serde_json::to_string(&made).unwrap(), r#"{"a":1,"b":2}"#);
    assert!(serde_json::from_str::<GoMap<String, i32>>("null").unwrap().is_nil());
    assert!(!serde_json::from_str::<GoMap<String, i32>>("{}").unwrap().is_nil());
}

// Live smoke: a remove-all request sends Go's nil []string as `null`; the decode answered InternalError
// ("invalid type: null, expected a sequence").
#[test]
fn remove_request_accepts_a_nil_site_list() {
    let r: s3lite_admin_types::SRRemoveReq = serde_json::from_str(r#"{"requestingDepID":"","sites":null,"all":true}"#).unwrap();
    assert!(r.RemoveAll && r.SiteNames.is_empty());
    let r: s3lite_admin_types::SRRemoveReq = serde_json::from_str(r#"{"requestingDepID":"d","sites":["a","b"],"all":false}"#).unwrap();
    assert_eq!(r.SiteNames, ["a", "b"]);
}
