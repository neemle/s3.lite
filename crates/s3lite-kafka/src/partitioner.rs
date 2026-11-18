//! sarama's default partitioner for keyed messages: FNV-1a (32 bit) of the key, as a signed number, modulo the partition
//! count, negated when negative.
use std::num::NonZeroUsize;

/// The index into the sorted partition list a message with `key` goes to.
pub(crate) fn hash_partition(key: &[u8], partitions: NonZeroUsize) -> usize {
    let mut hash: u32 = 0x811c_9dc5;
    for byte in key {
        hash ^= u32::from(*byte);
        hash = hash.wrapping_mul(0x0100_0193);
    }
    let remainder = i64::from(hash as i32) % partitions.get() as i64;
    remainder.unsigned_abs() as usize
}

#[cfg(test)]
mod tests;
