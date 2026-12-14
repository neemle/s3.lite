//! The test vectors written in node 1B of the specification.

use super::support::{BLOCK, HASH, chunks_without, coder};
use crate::bitrot;
use xxhash_rust::xxh64::Xxh64;

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[test]
fn the_keyed_hash_gives_the_specified_chain() {
    let mut message = Vec::new();
    let mut last = [0; HASH];
    for _ in 0..32 {
        last = bitrot::hash(&message);
        message.extend_from_slice(&last);
    }
    assert_eq!(
        hex(&last),
        "39c0407ed3f01b18d22c85db4aeff11e060ca5f43131b0126731ca197cd42313"
    );
}

/// Encodes the bytes 0..=255, loses shard 0, rebuilds it and digests every shard after its index.
fn rebuilt_digest(data_shards: u8, parity_shards: u8) -> String {
    let coder = coder(data_shards, parity_shards, BLOCK);
    let block: Vec<u8> = (0..=255).collect();
    let chunks = coder.encode_block(&block).expect("encodes");
    let decoded = coder.decode_block(256, &chunks_without(&chunks, 1)).expect("rebuilds");
    let rebuilt = coder.encode_block(&decoded.data).expect("encodes again");
    let mut digest = Xxh64::new(0);
    for (i, chunk) in rebuilt.iter().enumerate() {
        digest.update(&[i as u8]);
        digest.update(&chunk[HASH..]);
    }
    assert_eq!(rebuilt, chunks);
    format!("{:016x}", digest.digest())
}

#[test]
fn parity_and_rebuilding_give_the_specified_digests() {
    let specified = [
        (2, 2, "23fb21be2496f5d3"),
        (3, 2, "e64927daef76435a"),
        (4, 2, "62b9552945504fef"),
        (8, 4, "03ba5e9b41bf07f0"),
        (12, 3, "d5ce58368ae90b13"),
        (14, 1, "78a28bbaec57996e"),
    ];
    for (data_shards, parity_shards, digest) in specified {
        assert_eq!(
            rebuilt_digest(data_shards, parity_shards),
            digest,
            "{data_shards},{parity_shards}"
        );
    }
}
