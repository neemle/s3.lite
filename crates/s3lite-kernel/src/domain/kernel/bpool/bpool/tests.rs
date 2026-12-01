use super::new_byte_pool_cap;

#[test]
fn returning_a_buffer_used_for_a_smaller_shard_restores_the_pool_width() {
    let pool = new_byte_pool_cap(1, 128, 256);
    let mut shard = pool.get_value();
    let allocation = shard.as_ptr();
    shard.truncate(64);
    shard[0] = 42;
    pool.put(shard);

    let next = pool.get_value();
    assert_eq!(next.as_ptr(), allocation);
    assert_eq!(next.capacity(), 256);
    assert_eq!(next.len(), pool.width());
    assert_eq!(next[0], 42);
    assert!(next[64..].iter().all(|byte| *byte == 0));
}
