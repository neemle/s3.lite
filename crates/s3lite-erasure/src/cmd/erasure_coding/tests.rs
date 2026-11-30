use super::*;

#[test]
fn shard_counts_that_overflow_the_total_are_rejected() {
    let result = new_erasure(&Ctx::background(), usize::MAX, 1, 1024);
    assert!(matches!(result, Err(error) if matches!(error.downcast_ref::<ShardError>(), Some(ShardError::MaxShardNum))));
    assert!(matches!(ShardCoder::new(usize::MAX, 1), Err(ShardError::MaxShardNum)));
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
    check_erasure_digests(SELF_TEST_WANT).unwrap();
}

#[test]
fn a_configuration_that_cannot_rebuild_its_lost_shard_fails_the_self_test() {
    assert!(check_erasure_digests(&[([3, 0], 0)]).is_err(), "without parity there is nothing to rebuild the first shard from");
}
