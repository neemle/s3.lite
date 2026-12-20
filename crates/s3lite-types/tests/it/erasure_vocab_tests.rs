//! The erasure vocabulary: the walk options that travel to the other nodes, and the algorithm table.
use crate::codec_check_tests::codec;
use s3lite_types::reloc::erasure::{BLAKE2B512, BitrotAlgorithm, HIGHWAY_HASH256, HIGHWAY_HASH256_S, SHA256, TIME_SENTINEL1970, WalkDirOptions};
use s3lite_logger::internal::logger;
use s3lite_stored_model::WholeFileDigest;

codec!(
    walk_dir_options,
    WalkDirOptions,
    WalkDirOptions {
        bucket: "bucket".into(),
        base_dir: "dir/".into(),
        recursive: true,
        report_not_found: true,
        filter_prefix: "pre".into(),
        forward_to: "pre/z".into(),
        limit: 100,
        disk_id: "disk".into(),
    }
);

#[test]
fn the_sentinel_time_is_one_nanosecond_after_the_epoch() {
    assert_eq!(TIME_SENTINEL1970.unix_nanos(), 1);
}

// ---- algorithms ----

fn payload_of_panic(panic: Box<dyn std::any::Any + Send>) -> bool {
    panic.downcast_ref::<logger::ErrCriticalT>().is_some()
}

#[test]
fn an_algorithm_that_does_not_exist_fails_critically() {
    let unknown = BitrotAlgorithm(99);
    assert!(payload_of_panic(std::panic::catch_unwind(|| unknown.string()).err().unwrap()));
}

#[test]
fn every_algorithm_has_its_name_and_the_digest_the_shard_format_computes_for_it() {
    for (algorithm, name, digest) in [
        (SHA256, "sha256", WholeFileDigest::Sha256),
        (BLAKE2B512, "blake2b", WholeFileDigest::Blake2b512),
        (HIGHWAY_HASH256, "highwayhash256", WholeFileDigest::HighwayHash256),
        (HIGHWAY_HASH256_S, "highwayhash256S", WholeFileDigest::HighwayHash256),
    ] {
        assert_eq!(algorithm.string(), name);
        assert_eq!(algorithm.to_string(), name);
        assert_eq!(algorithm.whole_file_digest(), Some(digest), "{name}");
    }
    assert_eq!(BitrotAlgorithm(99).whole_file_digest(), None, "a number that is no algorithm has no digest");
}
