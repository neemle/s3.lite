use s3lite_types::cmd::{
CHECK_PART_DISK_NOT_FOUND, CHECK_PART_FILE_CORRUPT, CHECK_PART_FILE_NOT_FOUND,
CHECK_PART_SUCCESS, CHECK_PART_UNKNOWN, CHECK_PART_VOLUME_NOT_FOUND,
};
use s3lite_types::cmd::StorageError;
use s3lite_types::reloc::erasure::{BLAKE2B512, HIGHWAY_HASH256, HIGHWAY_HASH256_S, HealthResult, HealthResultESHealth, SHA256, bitrot_shard_file_size, conv_part_err_to_int};

#[test]
fn a_health_result_lists_the_sets() {
    let mut result = HealthResult::default();
    assert_eq!(result.string(), "");
    result.es_health = vec![
        HealthResultESHealth { pool_id: 0, set_id: 1, healthy: true, ..Default::default() },
        HealthResultESHealth { pool_id: 2, set_id: 3, healthy: false, ..Default::default() },
    ];
    // the separator follows every set but the first (as the reference does): the sets run together
    assert_eq!(result.string(), "(Pool: 0 Set: 1 Healthy: true)(Pool: 2 Set: 3 Healthy: false) | ");
}

#[test]
fn the_bitrot_algorithms_hash_name_and_size_their_shards() {
    let mut sha = SHA256.new();
    sha.write_from(b"abc").unwrap();
    assert_eq!(hex::encode(sha.sum(&[])), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    assert_eq!((sha.size(), sha.block_size()), (32, 64));
    sha.reset();
    assert_eq!(hex::encode(sha.sum(&[])), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
    assert_eq!(sha.sum(b"prefix").len(), 6 + 32, "the sum is appended to what is given");

    assert_eq!((BLAKE2B512.new().size(), BLAKE2B512.new().block_size()), (64, 128));
}

#[test]
fn the_highway_hashes_are_deterministic_and_stream() {
    for algorithm in [HIGHWAY_HASH256, HIGHWAY_HASH256_S] {
        let mut hash = algorithm.new();
        std::io::Write::write_all(&mut hash, b"shard bytes").unwrap();
        std::io::Write::flush(&mut hash).unwrap();
        let sum = hash.sum(&[]);
        assert_eq!((sum.len(), hash.size(), hash.block_size()), (32, 32, 32));
        let mut again = algorithm.new();
        again.write_from(b"shard bytes").unwrap();
        assert_eq!(again.sum(&[]), sum, "the same bytes give the same sum");
    }
}

#[test]
fn only_the_streaming_algorithm_stores_a_hash_per_shard() {
    assert_eq!(bitrot_shard_file_size(100, 10, SHA256), 100);
    assert_eq!(bitrot_shard_file_size(100, 10, HIGHWAY_HASH256_S), 100 + 10 * 32);
    assert_eq!(bitrot_shard_file_size(101, 10, HIGHWAY_HASH256_S), 101 + 11 * 32);
    assert_eq!(bitrot_shard_file_size(0, 10, HIGHWAY_HASH256_S), 0);
}

#[test]
fn a_failed_part_check_is_told_to_the_caller_as_a_number() {
    assert_eq!(conv_part_err_to_int(None), CHECK_PART_SUCCESS);
    assert_eq!(conv_part_err_to_int(Some(&StorageError::FileNotFound.into())), CHECK_PART_FILE_NOT_FOUND);
    assert_eq!(conv_part_err_to_int(Some(&StorageError::FileVersionNotFound.into())), CHECK_PART_FILE_NOT_FOUND);
    assert_eq!(conv_part_err_to_int(Some(&StorageError::FileCorrupt.into())), CHECK_PART_FILE_CORRUPT);
    assert_eq!(conv_part_err_to_int(Some(&StorageError::VolumeNotFound.into())), CHECK_PART_VOLUME_NOT_FOUND);
    assert_eq!(conv_part_err_to_int(Some(&StorageError::DiskNotFound.into())), CHECK_PART_DISK_NOT_FOUND);
    assert_eq!(conv_part_err_to_int(Some(&anyhow::anyhow!("other"))), CHECK_PART_UNKNOWN);
    assert_eq!(conv_part_err_to_int(Some(&anyhow::Error::new(StorageError::FileCorrupt).context("wrapped"))), CHECK_PART_FILE_CORRUPT);
}
