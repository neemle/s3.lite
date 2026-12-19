use super::*;
use s3lite_types::cmd::new_file_info;

fn layout(data: usize, block: i64) -> ErasureInfo {
    ErasureInfo { data_blocks: data, parity_blocks: 2, block_size: block, ..Default::default() }
}

fn is_corrupt<T: std::fmt::Debug>(result: Result<T>) -> bool {
    s3lite_errkit::has(&result.unwrap_err(), &StorageError::FileCorrupt)
}

#[test]
fn the_lengths_follow_the_block_size_and_the_data_shards() {
    let erasure = layout(4, 100);
    assert_eq!(shard_size(&erasure).unwrap(), 25);
    assert_eq!(data_length(&erasure, 0).unwrap(), 0);
    assert_eq!(data_length(&erasure, -1).unwrap(), -1);
    assert_eq!(data_length(&erasure, 100).unwrap(), 25);
    assert_eq!(data_length(&erasure, 250).unwrap(), 2 * 25 + 13);
    let standard = new_file_info("object", 2, 2).erasure;
    assert_eq!(data_length(&standard, 1000).unwrap(), 500);
}

#[test]
fn a_layout_the_shard_format_refuses_is_corrupt_metadata() {
    for erasure in [layout(0, 100), layout(4, 0), layout(4, -1), layout(300, 100), ErasureInfo::default()] {
        assert!(is_corrupt(data_length(&erasure, 10)), "{erasure:?}");
        assert!(is_corrupt(shard_size(&erasure)), "{erasure:?}");
    }
    let too_many_parity = ErasureInfo { parity_blocks: 300, ..layout(4, 100) };
    assert!(is_corrupt(data_length(&too_many_parity, 10)));
}

#[test]
fn a_part_size_no_file_can_have_is_corrupt_metadata() {
    assert!(is_corrupt(data_length(&layout(4, 100), -2)));
}
