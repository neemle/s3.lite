//! The stored tier configuration under the default profile: the section of a remote tier of the same product is written under
//! the vendor name and read under any name, so that what an earlier build stored is not lost.
#[path = "../../../tests/vendor_fixture/mod.rs"]
mod vendor_fixture;
use crate::tier_msgp::is_srv_section;
use crate::{TierConfig, SRV};
use s3lite_msgp as msgp;

const STORED_BEFORE: &str = include_str!("../../../tests/fixtures/vendor_compat_bytes/tier_config.msgp.hex");

fn read(bytes: &[u8]) -> TierConfig {
    let mut config = TierConfig::default();
    assert!(config.unmarshal_msg(bytes).unwrap().is_empty());
    config
}

#[test]
fn what_an_earlier_build_stored_is_read_and_written_back_under_the_default_name() {
    let config = read(&vendor_fixture::unhex(STORED_BEFORE));
    let section = config.srv.clone().expect("the remote tier survives");
    assert_eq!((config.type_, config.name.as_str()), (SRV, "WARM"));
    assert_eq!((section.endpoint.as_str(), section.access_key.as_str(), section.secret_key.as_str()), ("http://warm:9000", "ak", "sk"));
    assert_eq!((section.bucket.as_str(), section.prefix.as_str(), section.region.as_str()), ("tier", "p", "r"));
    let written = config.marshal_msg(Vec::new()).unwrap();
    assert!(written.windows(7).any(|window| window == b"\xa6S3lite"), "written under the default name");
    assert_eq!(read(&written), config);
}

#[test]
fn an_unknown_member_that_is_not_a_section_is_skipped_and_a_nil_section_is_no_section() {
    let mut bytes = msgp::append_map_header(Vec::new(), 2);
    bytes = msgp::append_string(bytes, "Later");
    bytes = msgp::append_int(bytes, 1);
    bytes = msgp::append_string(bytes, "S3lite");
    bytes = msgp::append_nil(bytes);
    assert_eq!(read(&bytes), TierConfig::default());
}

#[test]
fn only_the_default_profile_takes_a_section_under_another_name() {
    let map = msgp::append_map_header(Vec::new(), 0);
    let number = msgp::append_int(Vec::new(), 1);
    assert!(is_srv_section("Own", false, "Own", &number));
    assert!(is_srv_section("Own", true, "Other", &map));
    assert!(!is_srv_section("Own", true, "Other", &number));
    assert!(!is_srv_section("Own", false, "Other", &map));
}
