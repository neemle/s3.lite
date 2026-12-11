//! The stored section of a remote tier follows the vendor name; the keys of the admin JSON are the product's own.
#[path = "../../../tests/vendor_fixture/mod.rs"]
mod vendor_fixture;
use crate::tier_msgp::STORED_SRV_SECTION;

#[test]
fn the_stored_names_follow_the_vendor_profile() {
    vendor_fixture::assert_parity("admin-types", &[("STORED_SRV_SECTION", &STORED_SRV_SECTION)]);
}

#[test]
fn a_health_report_is_read_back_through_its_keys() {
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
fn a_remote_tier_of_the_same_product_is_named_by_the_product_name_and_by_its_brand_spelling() {
    use crate::tier::{TierType, SRV};
    for name in ["s3lite", "S3lite"] {
        assert_eq!(TierType::from_name(name), SRV, "{name}");
    }
}
