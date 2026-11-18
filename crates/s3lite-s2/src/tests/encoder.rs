//! The block encoder: every element layout it emits decodes back, and the match finder's decisions (repeat offsets, long
//! offsets, matches extended backwards, blocks that do not compress) produce blocks that decode to the input.
use crate as s2;
use crate::encoder::{emit_copy, emit_literal, emit_repeat, encode_block};
use crate::format::append_uvarint;

/// Deterministic pseudo random bytes (xorshift).
pub(super) fn random_bytes(length: usize, seed: u64) -> Vec<u8> {
    let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    (0..length)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 24) as u8
        })
        .collect()
}

fn model_copy(decoded: &mut Vec<u8>, offset: usize, length: usize) {
    for _ in 0..length {
        decoded.push(decoded[decoded.len() - offset]);
    }
}

fn block_of(decoded_length: usize, body: &[u8]) -> Vec<u8> {
    let mut block = Vec::new();
    append_uvarint(&mut block, decoded_length as u64);
    block.extend_from_slice(body);
    block
}

#[test]
fn literals_of_every_length_class_decode() {
    for length in [1usize, 60, 61, 256, 257, 65_536, 65_537, 1 << 24, (1 << 24) + 1] {
        let data = random_bytes(length, 3);
        let mut body = Vec::new();
        emit_literal(&mut body, &data);
        assert_eq!(s2::decode_value(&block_of(length, &body)).unwrap(), data, "literal of {length}");
    }
    let mut body = Vec::new();
    emit_literal(&mut body, &[]);
    assert!(body.is_empty(), "an empty literal emits nothing");
}

/// The step of an element sequence: a copy chooses its own layout, a repeat reuses the offset of the copy before it.
enum Step {
    Copy { offset: usize, length: usize },
    Repeat { offset: usize, length: usize },
}

/// A literal prefix of `prefix` bytes followed by the steps decodes to what the byte-wise model says.
fn assert_steps_decode(prefix: usize, steps: &[Step]) {
    let data = random_bytes(prefix, 5);
    let mut expected = data.clone();
    let mut body = Vec::new();
    emit_literal(&mut body, &data);
    for step in steps {
        match *step {
            Step::Copy { offset, length } => {
                emit_copy(&mut body, offset, length);
                model_copy(&mut expected, offset, length);
            }
            Step::Repeat { offset, length } => {
                emit_repeat(&mut body, offset, length);
                model_copy(&mut expected, offset, length);
            }
        }
    }
    assert_eq!(s2::decode_value(&block_of(expected.len(), &body)).unwrap(), expected);
}

#[test]
fn copies_of_every_layout_decode() {
    let layouts: &[(usize, usize)] = &[
        (100, 6),    // 2 byte element (tag 1)
        (100, 11),   // the largest length of the 2 byte element
        (100, 12),   // 3 byte element (tag 2)
        (3000, 5),   // an offset of 2048 or more needs the 3 byte element
        (100, 70),   // longer than 64 at a small offset: 8 bytes as tag 1, the rest as a repeat
        (3000, 100), // longer than 64: 60 bytes as tag 2, the rest as a repeat
        (70_000, 10),
        (70_000, 64),
        (70_000, 65), // a long offset, 64 bytes and a remainder below 4
        (70_000, 67),
        (70_000, 68), // a remainder of 4 is a repeat
        (70_000, 300),
    ];
    for &(offset, length) in layouts {
        assert_steps_decode(offset.max(100), &[Step::Copy { offset, length }]);
    }
}

#[test]
fn repeats_of_every_length_class_decode() {
    for (offset, length) in [(100usize, 4usize), (100, 8), (100, 9), (100, 11), (3000, 9), (100, 12), (100, 263), (100, 264), (100, 1000), (100, 65_795), (100, 65_796), (100, 70_000)] {
        assert_steps_decode(3000, &[Step::Copy { offset, length: 6 }, Step::Repeat { offset, length }]);
    }
}

/// Encodes with the match finder alone (no literal fallback) and checks the block decodes to the input.
fn assert_encodes_and_decodes(data: &[u8]) -> bool {
    let mut body = Vec::new();
    append_uvarint(&mut body, data.len() as u64);
    let compressed = encode_block(&mut body, data);
    if compressed {
        assert_eq!(s2::decode_value(&body).unwrap(), data, "a block the finder produced must decode");
    }
    assert_eq!(s2::decode_value(&s2::encode_value(data)).unwrap(), data);
    compressed
}

#[test]
fn small_and_incompressible_input_is_left_to_the_literal_fallback() {
    for length in [0usize, 1, 31] {
        assert!(!assert_encodes_and_decodes(&vec![0u8; length]), "{length} bytes are below the minimum");
    }
    assert!(assert_encodes_and_decodes(&[0u8; 32]), "32 equal bytes are one literal and one copy");
    assert!(!assert_encodes_and_decodes(&random_bytes(5000, 9)));
    assert!(!assert_encodes_and_decodes(&random_bytes(33, 10)));
}

#[test]
fn repeated_records_use_the_repeat_offset() {
    // the same distance over and over: the first copy has an explicit offset, the following ones are repeats
    let mut data = Vec::new();
    for round in 0..60u8 {
        data.extend_from_slice(b"record-header-0123456789");
        data.extend_from_slice(&[round, round.wrapping_mul(3), 0xaa]);
    }
    assert!(assert_encodes_and_decodes(&data));
    assert!(s2::encode_value(&data).len() < data.len() / 2);
}

#[test]
fn long_offsets_are_taken_for_long_matches_and_skipped_for_short_ones() {
    // The finder only indexes the positions it visits and visits every position only right after a match, so the
    // data puts a long run of zeros (one match) between the first bytes and their repeats.
    let head = random_bytes(200, 11);
    let mut data = head.clone();
    data.extend_from_slice(&[0u8; 70_000]);
    // a long copy far back is worth a 4 byte offset
    data.extend_from_slice(&head[..150]);
    data.extend_from_slice(&random_bytes(100, 12));
    // a 6 byte snippet from far back is not
    data.extend_from_slice(&head[40..46]);
    data.extend_from_slice(&random_bytes(30, 13));
    assert!(assert_encodes_and_decodes(&data));
}

#[test]
fn matches_start_before_the_position_that_found_them() {
    // The finder skips ahead over literals, so it finds a repeat of earlier data some bytes after its start (the phase
    // depends on the length of what came before) and extends the match backwards; a repeat that starts exactly where
    // the finder looks does not extend.
    for phase in 0..16 {
        let head = random_bytes(600 + phase, 14 + phase as u64);
        let mut data = head.clone();
        data.extend_from_slice(&head);
        assert!(assert_encodes_and_decodes(&data), "phase {phase}");
    }
}

#[test]
fn a_match_that_runs_to_the_end_ends_the_scan() {
    let base = random_bytes(500, 15);
    let mut data = base.clone();
    data.extend_from_slice(&base[100..400]);
    assert!(assert_encodes_and_decodes(&data));
}

#[test]
fn a_block_that_would_not_shrink_by_3_percent_is_given_up() {
    // nothing but literals: the output is larger than the input
    assert!(!assert_encodes_and_decodes(&random_bytes(4000, 16)));
    // a little compressible data at the end: a match is found, and the literals before it already exceed the limit
    for random_length in 3000..3060 {
        let mut data = random_bytes(random_length, random_length as u64);
        data.extend_from_slice(&[0u8; 40]);
        assert!(!assert_encodes_and_decodes(&data), "{random_length}");
    }
}
