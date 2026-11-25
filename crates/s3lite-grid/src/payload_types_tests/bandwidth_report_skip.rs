//! The bandwidth report skips every value it reads: a value cut short is refused with the reason.
use crate::internal::grid::*;
use s3lite_kernel::internal::bucket::bandwidth::BucketBandwidthReport;

#[test]
fn a_nested_value_that_is_cut_short_is_refused() {
    let mut report = BucketBandwidthReport::default();
    // one entry whose key is an array of two values that ends after the first value's header
    let error = RoundTripper::unmarshal_msg(&mut report, &[0x81, 0x92, 0xa1]).unwrap_err();
    assert!(error.to_string().starts_with("msgp: "), "{error}");
}
