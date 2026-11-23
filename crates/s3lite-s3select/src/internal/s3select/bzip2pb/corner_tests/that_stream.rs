use crate::internal::s3select::bzip2pb::bitstream::{
    BLOCK_MAGIC, BitWriter, EOS_MAGIC, find_trailing_magic_and_crc, scan, shift_right,
};
use crate::internal::s3select::bzip2pb::scanner::Scanner;
use crate::internal::s3select::bzip2pb::Bzip2Reader;
use std::io::{Cursor, Read};
use crate::internal::s3select::bzip2pb::corner_tests::constants::ODD_EQUAL;
use crate::internal::s3select::bzip2pb::corner_tests::block_stream::{decode, error_of};

#[test]
fn a_scan_that_fails_after_many_blocks_ends_the_stream_before_their_data() {
    let mut stream = ODD_EQUAL.repeat(6);
    stream.extend_from_slice(b"BZh9");
    stream.extend(std::iter::repeat_n(0xaau8, 1_000_000));
    let error = error_of(stream);
    assert_eq!(error, "failed to find next block within expected max buffer size of 930720");
}

#[test]
fn an_empty_stream_that_is_not_preceded_by_a_header_is_not_cut_off() {
    // header, 5 bytes that are not a header, the end of stream with a zero checksum
    let stream = [b"BZh9".to_vec(), vec![1, 2, 3, 4, 5], EOS_MAGIC.to_vec(), vec![0, 0, 0, 0]].concat();
    assert!(decode(stream).is_err());
}

#[test]
fn the_first_word_of_the_block_magic_at_any_shift_followed_by_other_bits_is_not_the_magic() {
    for shift in 1..8usize {
        let mut word = [BLOCK_MAGIC[0], BLOCK_MAGIC[1], BLOCK_MAGIC[2], BLOCK_MAGIC[3], 0, 0];
        for _ in 0..shift {
            shift_right(&mut word);
        }
        // the bits before the magic are whatever they are; then what the magic would be at shift 0
        let mut buffer = word[..4].to_vec();
        buffer.extend_from_slice(&[0x53, 0x59, 0, 0, 0, 0, 0, 0]);
        assert_eq!(scan(&buffer), (-1, -1), "shift {shift}");
    }
}
