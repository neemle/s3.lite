//! The stream index: building it while writing, thinning it, serializing it and loading it back, and the errors of
//! malformed index chunks.
use crate as s2;
use crate::format::{append_varint, CHUNK_TYPE_INDEX, S2_INDEX_HEADER, S2_INDEX_TRAILER};
use crate::index::Index;

const MIB: i64 = 1 << 20;

fn varints(values: &[i64]) -> Vec<u8> {
    let mut bytes = Vec::new();
    for &value in values {
        append_varint(&mut bytes, value);
    }
    bytes
}

/// An index chunk whose body (after the index header) is exactly `body`: no size and no trailer unless `body` has them.
fn raw_index(body: &[u8]) -> Vec<u8> {
    let length = S2_INDEX_HEADER.len() + body.len();
    let mut bytes = vec![CHUNK_TYPE_INDEX, length as u8, (length >> 8) as u8, (length >> 16) as u8];
    bytes.extend_from_slice(S2_INDEX_HEADER);
    bytes.extend_from_slice(body);
    bytes
}

/// The fields of an index body: the totals, the block size estimate and the entry count, then the flag byte.
fn fields(total_uncompressed: i64, total_compressed: i64, estimate: i64, entries: i64, flag: Option<u8>) -> Vec<u8> {
    let mut bytes = varints(&[total_uncompressed, total_compressed, estimate, entries]);
    bytes.extend(flag);
    bytes
}

fn load_error(chunk: &[u8]) -> String {
    Index::default().load(chunk).unwrap_err().to_string()
}

const CORRUPT: &str = "s2: corrupt input";

/// A serialized index of the given (compressed, uncompressed) entries.
fn serialized(block: usize, entries: &[(i64, i64)], total_uncompressed: i64, total_compressed: i64) -> Vec<u8> {
    let mut index = Index::default();
    index.reset(block);
    for &(compressed, uncompressed) in entries {
        index.add(compressed, uncompressed);
    }
    index.append_to(total_uncompressed, total_compressed)
}

fn loaded(bytes: &[u8]) -> Index {
    let mut index = Index::default();
    assert!(index.load(bytes).unwrap().is_empty());
    index
}

#[test]
fn entries_are_added_only_when_far_enough_apart_and_in_order() {
    let entries = [
        (0, 0),
        (100, 0),               // the same uncompressed offset: the entry moves to the new compressed start
        (200, MIB / 2),         // too close to the last entry
        (1000, 2 * MIB),        // far enough: added
        (500, 5 * MIB),         // goes back in the compressed stream: ignored
        (2000, MIB),            // goes back in the uncompressed stream: ignored
        (2000, 2 * MIB + 10),   // too close again: ignored
    ];
    let index = loaded(&serialized(MIB as usize, &entries, 3 * MIB, 5000));
    assert_eq!((index.total_uncompressed, index.total_compressed), (3 * MIB, 5000));
    assert_eq!(index.find(5).unwrap(), (100, 0));
    assert_eq!(index.find(2 * MIB + 5).unwrap(), (1000, 2 * MIB));
    assert_eq!(index.find(3 * MIB).unwrap(), (1000, 2 * MIB));
}

#[test]
fn regular_irregular_and_empty_indexes_round_trip() {
    // offsets that are multiples of the block size estimate are not stored
    let regular = serialized(MIB as usize, &[(0, 0), (100, MIB), (250, 2 * MIB), (400, 3 * MIB)], 4 * MIB, 600);
    let index = loaded(&regular);
    assert_eq!(index.find(3 * MIB + 1).unwrap(), (400, 3 * MIB));
    assert_eq!(index.find(MIB + 1).unwrap(), (100, MIB));
    // irregular spacing is stored: in the middle, and from the very first entry on
    let irregular = serialized(MIB as usize, &[(0, 0), (500, MIB + 5), (900, 3 * MIB)], 4 * MIB, 1200);
    assert_eq!(loaded(&irregular).find(2 * MIB).unwrap(), (500, MIB + 5));
    let shifted = loaded(&serialized(MIB as usize, &[(40, 7 * MIB)], 8 * MIB, 900));
    assert_eq!(shifted.find(7 * MIB + 1).unwrap(), (40, 7 * MIB));
    assert_eq!(shifted.find(MIB).unwrap(), (0, 0), "before the first entry");
    // no entries at all
    let empty = loaded(&serialized(MIB as usize, &[], 10, 20));
    assert_eq!(empty.find(5).unwrap(), (0, 0));
}

#[test]
fn find_resolves_offsets_from_the_end_and_rejects_the_impossible() {
    let index = loaded(&serialized(MIB as usize, &[(0, 0), (100, MIB)], 10 * MIB, 5000));
    assert_eq!(index.find(-1).unwrap(), (100, MIB), "counted from the end");
    assert_eq!(index.find(10 * MIB).unwrap(), (100, MIB), "the end itself");
    assert_eq!(index.find(-10 * MIB - 1).unwrap_err().to_string(), "s2: seek before start of file");
    assert_eq!(index.find(10 * MIB + 1).unwrap_err().to_string(), "EOF");
    let mut unloaded = Index::default();
    unloaded.reset(MIB as usize);
    assert_eq!(unloaded.find(0).unwrap_err().to_string(), CORRUPT);
}

#[test]
fn thinning_keeps_every_nth_entry_of_a_large_index() {
    // small blocks: 3000 entries, each a megabyte apart, are thinned to every third
    let entries: Vec<(i64, i64)> = (0..3000).map(|index| (index * 1000, index * MIB)).collect();
    let index = loaded(&serialized(4096, &entries, 3000 * MIB, 3_000_000));
    assert_eq!(index.find(5 * MIB).unwrap(), (3000, 3 * MIB));
    assert_eq!(index.find(2999 * MIB).unwrap(), (2997 * 1000, 2997 * MIB));
    // a large index: 70000 entries, over the limit of 65536, every second one stays
    let entries: Vec<(i64, i64)> = (0..70_000).map(|index| (index * 10, index * MIB)).collect();
    let index = loaded(&serialized(MIB as usize, &entries, 70_000 * MIB, 700_000));
    assert_eq!(index.find(5 * MIB).unwrap(), (40, 4 * MIB));
    // a small index with big blocks is left alone
    let entries: Vec<(i64, i64)> = (0..10).map(|index| (index * 10, index * MIB)).collect();
    assert_eq!(loaded(&serialized(MIB as usize, &entries, 10 * MIB, 100)).find(5 * MIB).unwrap(), (50, 5 * MIB));
}

#[test]
fn a_chunk_that_is_not_a_whole_index_is_rejected() {
    let valid = serialized(MIB as usize, &[(0, 0), (100, MIB)], 2 * MIB, 200);
    assert_eq!(load_error(&valid[..10]), "unexpected EOF");
    let mut wrong_type = valid.clone();
    wrong_type[0] = 0x98;
    assert_eq!(load_error(&wrong_type), CORRUPT);
    assert_eq!(load_error(&valid[..valid.len() - 3]), "unexpected EOF", "the chunk is longer than the input");
    let mut wrong_header = valid.clone();
    wrong_header[4] = b'x';
    assert_eq!(load_error(&wrong_header), "s2: unsupported input");
}

#[test]
fn malformed_index_fields_are_corrupt() {
    let padding = [0u8; 12];
    let cases: Vec<(&str, Vec<u8>)> = vec![
        ("negative total", [fields(-1, 0, MIB, 0, Some(0)), padding.to_vec()].concat()),
        ("negative block size", [fields(0, 0, -1, 0, Some(0)), padding.to_vec()].concat()),
        ("negative entry count", [fields(0, 0, MIB, -1, Some(0)), padding.to_vec()].concat()),
        ("too many entries", [fields(0, 0, MIB, 65_537, Some(0)), padding.to_vec()].concat()),
        ("an invalid flag", [fields(0, 0, MIB, 0, Some(2)), padding.to_vec()].concat()),
        ("a cut total", vec![0xff; 12]),
        ("a cut compressed total", [varints(&[5]), vec![0xff; 12]].concat()),
        ("a cut block size", [varints(&[5, 5]), vec![0xff; 12]].concat()),
        ("a cut entry count", [varints(&[5, 5, MIB]), vec![0xff; 12]].concat()),
        ("a cut uncompressed offset", [fields(0, 0, MIB, 2, Some(1)), vec![0xff; 12]].concat()),
        ("a first uncompressed offset below zero", [fields(0, 0, MIB, 1, Some(1)), varints(&[-5]), varints(&[0]), padding.to_vec()].concat()),
        ("uncompressed offsets that do not grow", [fields(0, 0, MIB, 2, Some(1)), varints(&[0, -MIB - 5]), varints(&[0, 0]), padding.to_vec()].concat()),
        ("a cut compressed offset", [fields(0, 0, MIB, 2, Some(0)), varints(&[10]), vec![0xff; 12]].concat()),
        ("a first compressed offset below zero", [fields(0, 0, MIB, 1, Some(0)), varints(&[-5]), padding.to_vec()].concat()),
        ("compressed offsets that do not grow", [fields(0, 0, MIB, 2, Some(0)), varints(&[10, -MIB]), padding.to_vec()].concat()),
    ];
    for (name, body) in cases {
        assert_eq!(load_error(&raw_index(&body)), CORRUPT, "{name}");
    }
}

#[test]
fn a_missing_flag_or_trailer_is_an_unexpected_end() {
    // the body ends right after the entry count: there is no flag byte
    assert_eq!(load_error(&raw_index(&fields(0, 0, MIB, 0, None))), "unexpected EOF");
    // the body ends after the flag: the size and the trailer are missing
    assert_eq!(load_error(&raw_index(&fields(0, 0, MIB, 0, Some(0)))), "unexpected EOF");
}

#[test]
fn a_wrong_trailer_is_corrupt_and_what_follows_it_is_returned() {
    let valid = serialized(MIB as usize, &[(0, 0), (100, MIB)], 2 * MIB, 200);
    let mut wrong = valid.clone();
    let last = wrong.len() - 1;
    wrong[last] ^= 0x55;
    assert_eq!(load_error(&wrong), CORRUPT);
    let mut with_tail = valid.clone();
    with_tail.extend_from_slice(b"tail");
    assert_eq!(Index::default().load(&with_tail).unwrap(), b"tail");
    assert!(valid.ends_with(S2_INDEX_TRAILER));
}

#[test]
fn the_compact_form_drops_the_headers_and_restores_them() {
    let full = serialized(MIB as usize, &[(0, 0), (100, MIB)], 2 * MIB, 200);
    let compact = s2::remove_index_headers(&full);
    assert_eq!(compact.len(), full.len() - 20);
    assert_eq!(s2::restore_index_headers(&compact), full);
    assert!(s2::restore_index_headers(&[]).is_empty());

    assert!(s2::remove_index_headers(&full[..20]).is_empty(), "too short");
    let mut wrong_type = full.clone();
    wrong_type[0] = 0x98;
    assert!(s2::remove_index_headers(&wrong_type).is_empty());
    assert!(s2::remove_index_headers(&full[..full.len() - 1]).is_empty(), "the chunk is longer than the input");
    let mut short_chunk = full.clone();
    short_chunk[1] = 10;
    short_chunk[2] = 0;
    assert!(s2::remove_index_headers(&short_chunk).is_empty(), "the chunk is too short to hold the headers");
    let mut wrong_header = full.clone();
    wrong_header[5] = b'x';
    assert!(s2::remove_index_headers(&wrong_header).is_empty());
    let mut wrong_trailer = full.clone();
    let last = wrong_trailer.len() - 1;
    wrong_trailer[last] ^= 1;
    assert!(s2::remove_index_headers(&wrong_trailer).is_empty());
}
