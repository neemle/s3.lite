use crate::support::{HASH, coder, pattern, present};
use s3lite_ports::ports::shards::ShardFormat;
use s3lite_stored_model::{BlockSpan, ShardError, ShardGeometry, ShardState};
use s3lite_v1_shards::V1Shards;
use xxhash_rust::xxh64::Xxh64;

fn refusal(data_shards: u8, parity_shards: u8, block_size: i64) -> Option<ShardError> {
    let geometry = ShardGeometry { data_shards, parity_shards, block_size };
    V1Shards.coder(geometry).err()
}

#[test]
fn a_geometry_no_set_can_hold_is_refused_with_its_reason() {
    let cases = [
        ((0, 1, 8), "no data shards"),
        ((200, 57, 8), "more than 256 shards"),
        ((255, 255, 8), "more than 256 shards"),
        ((2, 1, 0), "block size not positive"),
        ((2, 1, -1), "block size not positive"),
    ];
    for ((data, parity, block), reason) in cases {
        assert_eq!(refusal(data, parity, block), Some(ShardError::Invalid(reason)));
    }
    // up to 256 shards are coded, also more than a set has drives today and more parity than data
    for (data, parity) in [(8, 8), (9, 8), (2, 3), (128, 128), (255, 1)] {
        assert_eq!(refusal(data, parity, 8), None, "{data}+{parity}");
    }
}

#[test]
fn lengths_count_the_shard_bytes_and_a_hash_per_block() {
    let coder = coder(2, 1, 8);
    assert_eq!(coder.data_length(Some(20)), Ok(Some(10)));
    assert_eq!(coder.file_length(Some(20)), Ok(Some(10 + 3 * HASH as u64)));
    assert_eq!(coder.file_length(Some(0)), Ok(Some(0)));
    assert_eq!(coder.data_length(None), Ok(None));
    assert_eq!(coder.file_length(None), Ok(None));
}

#[test]
fn blocks_lie_one_after_another_in_a_shard_file() {
    let coder = coder(2, 1, 8);
    let span = |offset, chunk_length, block_length| Ok(Some(BlockSpan { offset, chunk_length, block_length }));
    assert_eq!(coder.block_span(20, 0), span(0, 36, 8));
    assert_eq!(coder.block_span(20, 1), span(36, 36, 8));
    assert_eq!(coder.block_span(20, 2), span(72, 34, 4));
    assert_eq!(coder.block_span(20, 3), Ok(None));
    assert_eq!(coder.block_span(0, 0), Ok(None));
}

#[test]
fn lengths_beyond_the_address_space_are_refused_and_not_wrapped() {
    let out_of_range = ShardError::Invalid("length out of range");
    let tiny = coder(1, 0, 1);
    assert_eq!(tiny.file_length(Some(u64::MAX)), Err(out_of_range));
    assert_eq!(tiny.block_span(u64::MAX, u64::MAX - 1), Err(out_of_range));
    let huge = coder(1, 0, i64::MAX);
    assert_eq!(huge.file_length(Some(u64::MAX)), Err(out_of_range));
}

/// Digest of every shard after its index, for the bytes 0..=255 with shard 0 lost and rebuilt.
fn rebuilt_digest(data_shards: u8, parity_shards: u8) -> String {
    let coder = coder(data_shards, parity_shards, 1 << 20);
    let block: Vec<u8> = (0..=255).collect();
    let chunks = coder.encode_block(&block).expect("encodes");
    let mut given = present(&chunks);
    given[0] = None;
    let decoded = coder.decode_block(256, &given).expect("rebuilds");
    assert_eq!(decoded.data, block);
    assert_eq!(decoded.states[0], ShardState::Missing);
    let mut digest = Xxh64::new(0);
    for (i, chunk) in chunks.iter().enumerate() {
        digest.update(&[i as u8]);
        digest.update(&chunk[HASH..]);
    }
    format!("{:016x}", digest.digest())
}

/// The test vectors of the specification of the on-disk form.
#[test]
fn parity_gives_the_specified_digests() {
    let specified = [
        (2, 2, "23fb21be2496f5d3"),
        (3, 2, "e64927daef76435a"),
        (4, 2, "62b9552945504fef"),
        (8, 4, "03ba5e9b41bf07f0"),
        (12, 3, "d5ce58368ae90b13"),
        (14, 1, "78a28bbaec57996e"),
    ];
    for (data_shards, parity_shards, digest) in specified {
        assert_eq!(rebuilt_digest(data_shards, parity_shards), digest, "{data_shards},{parity_shards}");
    }
}

#[test]
fn a_part_is_the_chunks_of_its_blocks_one_after_another() {
    let coder = coder(2, 1, 8);
    let part = pattern(20);
    let files = coder.encode_part(&part).expect("encodes");
    let mut expected = vec![Vec::new(); 3];
    for block in part.chunks(8) {
        for (file, chunk) in expected.iter_mut().zip(coder.encode_block(block).expect("encodes")) {
            file.extend(chunk);
        }
    }
    assert_eq!(files, expected);
    assert!(files.iter().all(|file| file.len() == 106));
    assert_eq!(&files[0][HASH..HASH + 4], &part[..4]);
    assert_eq!(&files[1][HASH..HASH + 4], &part[4..8]);
}

#[test]
fn nothing_to_store_makes_empty_chunks() {
    let coder = coder(2, 1, 8);
    assert_eq!(coder.encode_block(&[]), Ok(vec![Vec::new(); 3]));
    assert_eq!(coder.encode_part(&[]), Ok(vec![Vec::new(); 3]));
}

#[test]
fn a_block_longer_than_the_block_size_is_neither_coded_nor_read() {
    let coder = coder(2, 1, 8);
    let refused = ShardError::Invalid("block longer than the block size");
    assert_eq!(coder.encode_block(&pattern(9)), Err(refused));
    assert_eq!(coder.decode_block(9, &[None, None, None]), Err(refused));
}

#[test]
fn a_block_is_read_from_one_chunk_per_shard() {
    let coder = coder(2, 1, 8);
    let refused = Err(ShardError::Invalid("one input per shard is needed"));
    assert_eq!(coder.decode_block(8, &[None, None]), refused);
}

#[test]
fn a_chunk_that_does_not_hold_is_named_and_replaced_by_parity() {
    let coder = coder(2, 1, 8);
    let block = pattern(8);
    let chunks = coder.encode_block(&block).expect("encodes");
    let mut flipped = chunks[0].clone();
    flipped[HASH] ^= 1;
    let longer = [chunks[0].as_slice(), &[0]].concat();
    let cases = [
        (&chunks[0][..35], ShardState::Short),
        (&longer[..], ShardState::Damaged),
        (&flipped[..], ShardState::Damaged),
    ];
    for (first, state) in cases {
        let given = [Some(first), Some(chunks[1].as_slice()), Some(chunks[2].as_slice())];
        let decoded = coder.decode_block(8, &given).expect("two sound shards are enough");
        assert_eq!(decoded.data, block);
        assert_eq!(decoded.states, [state, ShardState::Sound, ShardState::Sound]);
    }
}

#[test]
fn fewer_sound_shards_than_data_shards_serve_nothing() {
    let coder = coder(2, 1, 8);
    let chunks = coder.encode_block(&pattern(8)).expect("encodes");
    let refused = coder.decode_block(8, &[None, Some(chunks[1].as_slice()), None]);
    assert_eq!(refused, Err(ShardError::TooFewShards { sound: 1, needed: 2 }));
}

#[test]
fn an_empty_block_is_read_without_shards_and_a_chunk_with_bytes_is_damaged() {
    let coder = coder(2, 1, 8);
    let decoded = coder.decode_block(0, &[Some(&[]), Some(&[1]), None]).expect("nothing to read");
    assert!(decoded.data.is_empty());
    assert_eq!(decoded.states, [ShardState::Sound, ShardState::Damaged, ShardState::Missing]);
}

#[test]
fn a_set_without_parity_needs_every_shard() {
    let coder = coder(2, 0, 8);
    let block = pattern(7);
    let chunks = coder.encode_block(&block).expect("encodes");
    assert_eq!(chunks.len(), 2);
    assert_eq!(coder.decode_block(7, &present(&chunks)).map(|decoded| decoded.data), Ok(block));
    let refused = coder.decode_block(7, &[Some(chunks[0].as_slice()), None]);
    assert_eq!(refused, Err(ShardError::TooFewShards { sound: 1, needed: 2 }));
}
