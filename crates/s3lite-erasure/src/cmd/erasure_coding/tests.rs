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
    assert_eq!(erasure.shard_size(), 4);
    assert_eq!(erasure.shard_file_size(-1), -1);
    assert_eq!(erasure.shard_file_size(0), 0);
    assert_eq!(erasure.shard_file_size(11), 6);
    assert_eq!(erasure.shard_file_offset(0, 7, 11), 4);
    assert_eq!(erasure.shard_file_offset(8, 3, 11), 6);
    assert_eq!(Erasure::default().shard_file_size(11), 0);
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
