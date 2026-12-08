//! The vendor-derived identifiers of this crate: the original under the compatibility profile (from the fixture), the same name
//! with the vendor name of the default profile under that one.
#[path = "../../../tests/vendor_fixture/mod.rs"]
mod vendor_fixture;
use crate::info::{env_vars_key, health_env_vars_key, srv_section_key, srv_version_key};
use crate::logger::LOG_KIND_SRV;
use crate::tier::srv_section_key as tier_section_key;
use crate::users::access_key_key;

#[test]
fn the_identifiers_follow_the_vendor_profile() {
    vendor_fixture::assert_parity("admin-types", &[
        ("ENV_VARS_KEY", &env_vars_key::KEY),
        ("HEALTH_ENV_VARS_KEY", &health_env_vars_key::KEY),
        ("HEALTH_SECTION_KEY", &srv_section_key::KEY),
        ("HEALTH_VERSION_KEY", &srv_version_key::KEY),
        ("TIER_SECTION_KEY", &tier_section_key::KEY),
        ("ACCESS_KEY_KEY", &access_key_key::KEY),
        ("LOG_KIND_SRV", &LOG_KIND_SRV),
    ]);
}

#[test]
fn a_health_report_and_a_tier_are_read_back_through_their_vendor_keys() {
    use crate::info::{HealthInfo, ServerInfo};
    let mut report = HealthInfo::default();
    report.srv.error = "partial".into();
    report.srv.info.deployment_id = "d".into();
    report.srv.info.servers = vec![ServerInfo { srv_env_vars: [("B".into(), "2".into()), ("A".into(), "1".into())].into(), ..Default::default() }];
    report.srv.info.metrics = Some(Default::default());
    let text = serde_json::to_string(&report).expect("a report");
    assert!(text.contains(r#""s3lite_env_vars":{"A":"1","B":"2"}"#), "{text}");
    for read in [serde_json::from_str::<HealthInfo>(&text), serde_json::from_value(serde_json::to_value(&report).expect("a value"))] {
        let read = read.expect("the report reads back");
        assert_eq!(read.srv.error, "partial");
        assert_eq!(read.srv.info.servers[0].srv_env_vars, report.srv.info.servers[0].srv_env_vars);
        assert_eq!(serde_json::to_string(&read).expect("a report"), text);
    }
}

#[test]
fn a_remote_tier_of_the_same_product_is_named_by_the_vendor_name_and_by_its_brand_spelling() {
    use crate::tier::{TierType, SRV};
    for name in ["s3lite", "S3lite"] {
        assert_eq!(TierType::from_name(name), SRV, "{name}");
    }
}
