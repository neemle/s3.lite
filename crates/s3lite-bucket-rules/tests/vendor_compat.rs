//! The notification ARN under the compatibility profile, in a process of its own: with the vendor name of the original server
//! installed, an ARN is parsed and printed with the original partition (recorded in `tests/fixtures/vendor_compat.txt`).
#[path = "../../../tests/vendor_fixture/mod.rs"]
mod vendor_fixture;
use s3lite_bucket_rules::internal::event::parse_arn;
use vendor_fixture::{expect, install_compat};

#[test]
fn an_arn_carries_the_partition_of_the_original_vendor() {
    install_compat();
    let text = format!("{}sqs:us-east-1:1:webhook", expect("arn_prefix"));
    let arn = parse_arn(&text).unwrap();
    assert_eq!(arn.region, "us-east-1");
    assert_eq!(arn.string(), text);
    let other = text.replacen(expect("arn_prefix"), "arn:other:", 1);
    assert!(parse_arn(&other).is_err(), "a partition of another name is refused");
}
