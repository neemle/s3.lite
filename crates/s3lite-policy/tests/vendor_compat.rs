//! The KMS resource of a policy under the compatibility profile, in a process of its own: with the vendor name of the original
//! server installed, a resource with the original partition is a KMS resource (recorded in `tests/fixtures/vendor_compat.txt`).
#[path = "../../../tests/vendor_fixture/mod.rs"]
mod vendor_fixture;
use s3lite_policy::domain::policy::parse_resource;
use vendor_fixture::{expect, install_compat};

#[test]
fn a_kms_resource_carries_the_partition_of_the_original_vendor() {
    install_compat();
    let text = format!("{}kms:::key-*", expect("arn_prefix"));
    let resource = parse_resource(&text).unwrap();
    assert_eq!(resource.string(), text);
    assert!(resource.match_resource("key-1"));
    assert!(!resource.match_resource("other-1"), "the pattern is the key name of the text, not a catch-all");
    assert!(!resource.match_resource(&text.replace('*', "1")), "a key is matched by its name, without the ARN prefix");
    assert!(parse_resource(&text.replacen(expect("arn_prefix"), "arn:other:", 1)).is_err(), "a partition of another name is refused");
}
