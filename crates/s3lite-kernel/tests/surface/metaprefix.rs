use s3lite_kernel::domain::kernel::vendor::Vendor;
use std::borrow::Cow;
use s3lite_kernel::domain::kernel::metaprefix::{MetaPrefix};
use crate::vendor_tests::compat_fixture;

#[test]
fn an_unset_prefix_is_the_one_of_the_profile() {
    let compat: &'static Vendor = Box::leak(Box::new(compat_fixture().0));
    assert_eq!(MetaPrefix::of(compat), MetaPrefix::upstream_of(compat));
    assert_eq!(MetaPrefix::default(), MetaPrefix::S3lite, "the tests run with the default profile");
}
