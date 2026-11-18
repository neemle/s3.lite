use super::*;

fn count(partitions: usize) -> NonZeroUsize {
    NonZeroUsize::new(partitions).expect("a test uses at least one partition")
}

#[test]
fn fnv1a_matches_the_reference_values() {
    // FNV-1a 32 of "" and "a": 0x811c9dc5, 0xe40c292c, taken as signed numbers
    let modulus = 1_000_000_007;
    assert_eq!(hash_partition(b"", count(modulus)), (0x811c_9dc5_u32 as i32 as i64).unsigned_abs() as usize % modulus);
    assert_eq!(hash_partition(b"a", count(modulus)), (0xe40c_292c_u32 as i32 as i64).unsigned_abs() as usize % modulus);
}

#[test]
fn a_single_partition_always_gets_everything() {
    assert_eq!(hash_partition(b"bucket/object", count(1)), 0);
}

#[test]
fn the_index_stays_in_range_and_the_same_key_stays_on_its_partition() {
    for partitions in 1..40 {
        let first = hash_partition(b"bucket/some/key.txt", count(partitions));
        assert!(first < partitions);
        assert_eq!(first, hash_partition(b"bucket/some/key.txt", count(partitions)));
    }
}
