//! sarama's default partitioner for keyed messages: FNV-1a (32 bit) of the key, as a signed number, modulo the partition
//! count, negated when negative.

/// The index into the sorted partition list a message with `key` goes to.
pub fn hash_partition(key: &[u8], partitions: usize) -> usize {
    assert!(partitions > 0, "a topic has at least one partition");
    let mut hash: u32 = 0x811c_9dc5;
    for byte in key {
        hash ^= u32::from(*byte);
        hash = hash.wrapping_mul(0x0100_0193);
    }
    let remainder = i64::from(hash as i32) % partitions as i64;
    remainder.unsigned_abs() as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fnv1a_matches_the_reference_values() {
        // FNV-1a 32 of "" and "a": 0x811c9dc5, 0xe40c292c
        assert_eq!(hash_partition(b"", 1_000_000_007), (0x811c_9dc5u32 as i32 as i64).unsigned_abs() as usize % 1_000_000_007);
        assert_eq!(hash_partition(b"a", 1_000_000_007), (0xe40c_292cu32 as i32 as i64).unsigned_abs() as usize % 1_000_000_007);
    }

    #[test]
    fn single_partition_always_zero() {
        assert_eq!(hash_partition(b"bucket/object", 1), 0);
    }

    #[test]
    fn index_stays_in_range() {
        for n in 1..40 {
            assert!(hash_partition(b"bucket/some/key.txt", n) < n);
        }
    }
}
