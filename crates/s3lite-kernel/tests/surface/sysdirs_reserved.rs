use s3lite_kernel::domain::kernel::sysdirs_reserved::{SysDirs, reserves};
use s3lite_kernel::domain::kernel::vendor::Vendor;
use crate::vendor_tests::compat_fixture;

#[test]
fn a_volume_reserves_the_name_of_its_vendor_whichever_profile_runs() {
    let (compat, _) = compat_fixture();
    let own = SysDirs::for_vendor(&Vendor::default());
    let foreign = SysDirs::for_vendor(&compat);
    assert_eq!((own.reserved_bucket(), foreign.reserved_bucket()), (Some("s3lite"), Some(compat.name())));
    assert_eq!((own.reserves("s3lite"), own.reserves(compat.name())), (true, false), "the native volume reserves the native name");
    assert_eq!((foreign.reserves(compat.name()), foreign.reserves("s3lite")), (true, false), "on the other volume `s3lite` is a bucket like any");
    assert_eq!((own.reserves(""), own.reserves("s3lite2")), (false, false));
}

#[test]
fn listing_and_loading_hide_the_name_of_the_volume_that_is_open() {
    use s3lite_kernel::domain::kernel::bucketname::is_reserved_or_invalid_bucket as hidden;
    let (compat, _) = compat_fixture();
    let (own, foreign) = (SysDirs::for_vendor(&Vendor::default()), SysDirs::for_vendor(&compat));
    for strict in [false, true] {
        assert_eq!((hidden("s3lite", strict, &own), hidden(compat.name(), strict, &own)), (true, false), "the native volume hides the native name only");
        assert_eq!((hidden(compat.name(), strict, &foreign), hidden("s3lite", strict, &foreign)), (true, false), "the other volume hides its own name only");
        assert!(hidden("s3lite/", strict, &own), "a listing entry ends with a slash");
    }
}

#[test]
fn a_name_without_the_shape_of_a_vendor_volume_reserves_nothing() {
    for name in [".custom", ".sys", "..sys", ".x.y"] {
        let dirs = SysDirs::new(name).unwrap();
        assert_eq!(dirs.reserved_bucket(), None, "{name}");
        assert!(!dirs.reserves(""), "{name}");
    }
    assert_eq!(SysDirs::new(".custom.sys").unwrap().reserved_bucket(), Some("custom"));
}
