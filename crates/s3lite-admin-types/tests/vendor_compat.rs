//! The remote-target ARN under the compatibility profile, in a process of its own: with the vendor name of the original server
//! installed, an ARN is parsed and printed with the original partition (recorded in `tests/fixtures/vendor_compat.txt`).
#[path = "../../../tests/vendor_fixture/mod.rs"]
mod vendor_fixture;
use s3lite_admin_types::*;
use vendor_fixture::{expect, install_compat, unhex};

#[test]
fn an_arn_carries_the_partition_of_the_original_vendor() {
    install_compat();
    let text = format!("{}replication:us-east-1:uuid-1:dest", expect("arn_prefix"));
    let arn = parse_arn(&text).unwrap();
    assert_eq!((arn.region.as_str(), arn.id.as_str(), arn.bucket.as_str()), ("us-east-1", "uuid-1", "dest"));
    assert_eq!(arn.string(), text);
    let other = text.replacen(expect("arn_prefix"), "arn:other:", 1);
    assert!(parse_arn(&other).is_err(), "a partition of another name is refused");
}

#[test]
fn a_remote_tier_is_stored_byte_for_byte_as_before() {
    install_compat();
    let section = TierSrv { endpoint: "http://warm:9000".into(), access_key: "ak".into(), secret_key: "sk".into(), bucket: "tier".into(), prefix: "p".into(), region: "r".into(), ..Default::default() };
    let config = TierConfig { version: TIER_CONFIG_VER.into(), type_: SRV, name: "WARM".into(), srv: Some(section), ..Default::default() };
    let recorded = unhex(include_str!("../../../tests/fixtures/vendor_compat_bytes/tier_config.msgp.hex"));
    assert_eq!(config.marshal_msg(Vec::new()).unwrap(), recorded);
    let mut read = TierConfig::default();
    read.unmarshal_msg(&recorded).unwrap();
    assert_eq!(read, config);
}
