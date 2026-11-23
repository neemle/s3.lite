//! The histograms of the data usage cache: object sizes and version counts fall into fixed intervals.
use crate::reloc::usage_cache::{
    DATA_USAGE_BUCKET_LEN, DATA_USAGE_VERSION_LEN, SizeHistogram, SizeHistogramV1,
    VersionsHistogram,
};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;

const KIB: i64 = 1024;
const MIB: i64 = 1024 * 1024;

fn sizes(values: &[i64]) -> SizeHistogram {
    let mut histogram = SizeHistogram::default();
    for value in values {
        histogram.add(*value);
    }
    histogram
}

#[test]
fn every_size_is_counted_in_exactly_one_interval() {
    let histogram = sizes(&[0, KIB - 1, KIB, 5 * MIB, 700 * MIB, i64::MAX]);
    assert_eq!(histogram.0.iter().sum::<u64>(), 6);
    let by_name = histogram.to_map();
    assert_eq!(by_name["LESS_THAN_1024_B"], 2);
    assert_eq!(by_name["GREATER_THAN_512_MB"], 2);
}

#[test]
fn the_interval_of_a_kilobyte_to_a_megabyte_counts_the_intervals_inside_it() {
    let histogram = sizes(&[2 * KIB, 100 * KIB, 300 * KIB, 600 * KIB, 5 * MIB]);
    let by_name = histogram.to_map();
    assert_eq!(by_name["BETWEEN_1024B_AND_1_MB"], 4, "the four sizes below a megabyte");
    assert_eq!(by_name["BETWEEN_1_MB_AND_10_MB"], 1);
    assert_eq!(by_name.len(), DATA_USAGE_BUCKET_LEN);
}

#[test]
fn a_legacy_histogram_moves_into_the_intervals_both_versions_have() {
    let legacy = SizeHistogramV1([1, 2, 3, 4, 5, 6, 7]);
    let mut migrated = SizeHistogram::default();
    migrated.merge_v1(&legacy);
    assert_eq!(migrated.0.iter().sum::<u64>(), 28, "nothing is lost on the way");
    let by_name = migrated.to_map();
    assert_eq!(by_name["LESS_THAN_1024_B"], 1);
    assert_eq!(by_name["GREATER_THAN_512_MB"], 7);
}

#[test]
fn a_version_count_falls_into_its_interval() {
    let mut histogram = VersionsHistogram::default();
    for versions in [1, 2, 5, 10_000_000] {
        histogram.add(versions);
    }
    assert_eq!(histogram.0.iter().sum::<u64>(), 4);
    let by_name = histogram.to_map();
    assert_eq!(by_name.len(), DATA_USAGE_VERSION_LEN);
    assert_eq!(by_name.values().sum::<u64>(), 4);
}
