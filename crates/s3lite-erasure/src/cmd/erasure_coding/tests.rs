use super::*;

#[test]
fn shard_counts_that_overflow_the_total_are_rejected() {
    let result = new_erasure(&Ctx::background(), usize::MAX, 1, 1024);
    assert!(
        matches!(result, Err(error) if matches!(error.downcast_ref::<ShardError>(), Some(ShardError::Invalid("more than 256 shards"))))
    );
}

#[test]
fn a_digest_that_differs_names_the_configuration() {
    let error = check_erasure_digests(&[([4, 2], 1)]).unwrap_err().to_string();
    assert!(error.contains("[d:4,p:2]") && error.contains("want 0x1"), "{error}");
}

#[test]
fn a_configuration_without_data_shards_cannot_be_tested() {
    assert!(check_erasure_digests(&[([0, 2], 0)]).is_err());
}

#[test]
fn the_digests_of_the_table_are_the_ones_the_coder_produces() {
    erasure_self_test().unwrap();
}

#[test]
fn a_configuration_that_cannot_rebuild_its_lost_shard_fails_the_self_test() {
    assert!(
        check_erasure_digests(&[([3, 0], 0)]).is_err(),
        "without parity there is nothing to rebuild the first shard from"
    );
}

#[test]
fn shard_geometry_respects_empty_objects_and_the_last_partial_block() {
    let ctx = Ctx::background();
    assert!(matches!(
        new_erasure(&ctx, 2, 1, 0),
        Err(error) if s3lite_errkit::has(&error, &RequestError::InvalidArgument)
    ));
    let erasure = new_erasure(&ctx, 2, 1, 8).unwrap();
    assert_eq!(erasure.shard_size().unwrap(), 4);
    assert_eq!(erasure.shard_file_size(-1).unwrap(), -1);
    assert_eq!(erasure.shard_file_size(0).unwrap(), 0);
    assert_eq!(erasure.shard_file_size(11).unwrap(), 6);
    assert_eq!(erasure.shard_file_offset(0, 7, 11).unwrap(), 4);
    assert_eq!(erasure.shard_file_offset(8, 3, 11).unwrap(), 6);
    assert!(Erasure::default().shard_file_size(11).is_err(), "the empty coder has no geometry to give a length");
    assert!(erasure.shard_file_size(-2).is_err(), "a negative length other than unknown is no length");
    assert!(erasure.shard_file_offset(8, 4, 11).is_err(), "a read past the end of the part");
    assert!(erasure.shard_file_offset(i64::MAX, 1, 11).is_err());
    assert!(erasure.shard_file_offset(-1, 1, 11).is_err());
    assert_eq!(erasure.shard_sizes([-1, 0, 11]).unwrap(), (4, [-1, 0, 6]));
    assert!(erasure.shard_sizes([11, -2]).is_err(), "a length that is no length");
    assert!(Erasure::default().shard_sizes([11]).is_err());
    assert_eq!(erasure.shard_read_sizes(8, 3, 11).unwrap(), (4, 6));
    assert!(erasure.shard_read_sizes(8, 4, 11).is_err());
    assert!(Erasure::default().shard_read_sizes(0, 1, 11).is_err());
    // a read of the whole part asks of each shard file what the part takes of it
    for total in [0, 1, 7, 8, 9, 11, 16, 17, 100] {
        assert_eq!(erasure.shard_file_offset(0, total, total).unwrap(), erasure.shard_file_size(total).unwrap(), "{total}");
    }
    assert!(erasure.shard_file_offset(5, -10, 11).is_err(), "a range that ends before the start of the part");
    assert!(erasure.shard_file_offset(0, 1, -1).is_err(), "a part of unknown length has no end to read to");
    assert!(Erasure::default().shard_size().is_err(), "the empty coder has no geometry to give a size");
    assert!(Erasure::default().shard_file_offset(0, 1, 11).is_err());
}

#[test]
fn reading_empty_or_complete_data_does_not_change_the_shards() {
    let ctx = Ctx::background();
    let erasure = new_erasure(&ctx, 2, 1, 4).unwrap();
    let mut empty = erasure.encode_data(&ctx, b"").unwrap();
    assert_eq!(empty, [Vec::<u8>::new(), Vec::new(), Vec::new()]);
    erasure.decode_data_blocks(&mut empty).unwrap();
    assert!(empty.iter().all(Vec::is_empty));

    let original = erasure.encode_data(&ctx, b"data").unwrap();
    let mut complete = original.clone();
    erasure.decode_data_blocks(&mut complete).unwrap();
    assert_eq!(complete, original);
}

#[test]
fn writers_use_the_pool_and_deadline_from_their_erasure_engine() {
    let ctx = Ctx::background();
    let pool = Arc::new(bpool::new_byte_pool_cap(4, 64, 128));
    let erasure = new_erasure(&ctx, 2, 1, 4).unwrap().with_pool(pool.clone());
    let timeout = Duration::from_secs(3);
    let io = erasure.shard_io(timeout);
    assert!(Arc::ptr_eq(&io.pool, &pool));
    assert_eq!(io.drive_timeout, timeout);
    assert_eq!(
        crate::env::EngineHost::drive_max_timeout(&crate::env::DefaultEngineHost),
        crate::internal::config::drive::Config::default().get_max_timeout()
    );
}

#[test]
fn coding_surfaces_invalid_empty_engines_and_missing_shard_sets() {
    let ctx = Ctx::background();
    let empty = Erasure::default();
    let error = empty.encode_data(&ctx, b"nonempty").unwrap_err();
    assert!(s3lite_errkit::has(&error, &ShardError::Invalid("no data shards")));
    let error = empty.decode_data_blocks(&mut [b"ab".to_vec(), Vec::new()]).unwrap_err();
    assert!(s3lite_errkit::has(&error, &ShardError::Invalid("no data shards")));
    let error = empty.decode_data_and_parity_blocks(&ctx, &mut []).unwrap_err();
    assert!(s3lite_errkit::has(&error, &ShardError::Invalid("no data shards")));

    let erasure = new_erasure(&ctx, 2, 1, 4).unwrap();
    let mut data = [b"ab".to_vec(), Vec::new(), Vec::new()];
    let error = erasure.decode_data_and_parity_blocks(&ctx, &mut data).unwrap_err();
    assert!(s3lite_errkit::has(&error, &ShardError::TooFewShards { sound: 1, needed: 2 }));
}

#[test]
fn a_geometry_beyond_256_shards_is_refused_and_one_of_exactly_256_codes() {
    let ctx = Ctx::background();
    let error = new_erasure(&ctx, 200, 100, 1024).err().unwrap();
    assert!(s3lite_errkit::has(&error, &ShardError::Invalid("more than 256 shards")));

    let erasure = new_erasure(&ctx, 255, 1, 1024).unwrap();
    let data: Vec<u8> = (0..600).map(|i| (i * 7) as u8).collect();
    let whole = erasure.encode_data(&ctx, &data).unwrap();
    assert_eq!(whole.len(), 256);
    let mut lost = whole.clone();
    lost[3] = Vec::new();
    erasure.decode_data_and_parity_blocks(&ctx, &mut lost).unwrap();
    assert_eq!(lost, whole);

    let too_many_data = new_erasure(&ctx, 256, 0, 1024).unwrap();
    let error = too_many_data.encode_data(&ctx, b"data").unwrap_err();
    assert!(s3lite_errkit::has(&error, &ShardError::Invalid("more than 256 shards")));
}

#[test]
fn a_set_that_lost_nothing_is_not_changed_by_a_full_rebuild() {
    let ctx = Ctx::background();
    let erasure = new_erasure(&ctx, 2, 1, 4).unwrap();
    let whole = erasure.encode_data(&ctx, b"data").unwrap();
    let mut same = whole.clone();
    erasure.decode_data_and_parity_blocks(&ctx, &mut same).unwrap();
    assert_eq!(same, whole);
}

#[test]
fn the_coder_is_built_once_and_only_when_it_is_first_needed() {
    let ctx = Ctx::background();
    let erasure = new_erasure(&ctx, 2, 1, 4).unwrap();
    assert!(erasure.coder.get().is_none(), "a geometry that never codes builds nothing");
    erasure.encode_data(&ctx, b"data").unwrap();
    let first = erasure.coder.get().expect("built by the first use") as *const _;
    erasure.encode_data(&ctx, b"more").unwrap();
    assert!(std::ptr::eq(first, erasure.coder.get().unwrap()), "the second use keeps it");
    assert!(erasure.clone().coder.get().is_some(), "a clone shares it");
}

#[test]
fn the_coder_refuses_more_parity_shards_than_a_shard_number_counts() {
    let mut erasure = Erasure::default();
    erasure.parity_blocks = 256;
    let error = erasure.encode_data(&Ctx::background(), b"data").unwrap_err();
    assert!(s3lite_errkit::has(&error, &ShardError::Invalid("more than 256 shards")));
}
