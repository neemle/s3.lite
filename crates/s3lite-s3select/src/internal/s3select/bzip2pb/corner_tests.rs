//! The BZIP2 reader on the streams the Go vectors do not have: concatenated streams (empty ones, ones that end at every bit
//! offset), a window of more than 930 KiB, runs, a stream without a block, damaged headers, a source that fails; and the bit
//! search and the bit writer against a bit by bit reference.
use super::bitstream::{find_trailing_magic_and_crc, scan, shift_right, BitWriter, BLOCK_MAGIC, EOS_MAGIC};
use super::scanner::Scanner;
use super::Bzip2Reader;
use std::io::{Cursor, Read};

const MULTI_BLOCK: &[u8] = include_bytes!("../../../../tests/fixtures/bzip2/multi_block.bz2");
const SMALL: &[u8] = include_bytes!("../../../../tests/fixtures/bzip2/small.bz2");
const RUNS: &[u8] = include_bytes!("../../../../tests/fixtures/bzip2/runs.bz2");
const EMPTY: &[u8] = include_bytes!("../../../../tests/fixtures/bzip2/empty.bz2");

fn decode(bytes: Vec<u8>) -> std::io::Result<Vec<u8>> {
    let mut out = Vec::new();
    Bzip2Reader::new(Box::new(Cursor::new(bytes))).read_to_end(&mut out).map(|_| out)
}

fn error_of(bytes: Vec<u8>) -> String {
    decode(bytes).unwrap_err().to_string()
}

fn multi_block_text() -> Vec<u8> {
    let mut expected = Vec::new();
    let mut row = 0usize;
    while expected.len() < 350_000 {
        expected.extend_from_slice(format!("{},name{},{}\n", row % 100, row % 97, row % 10).as_bytes());
        row += 1;
    }
    expected
}

fn runs_text() -> Vec<u8> {
    [&b"abcd"[..], b"aaaa", &[b'b'; 5], &[b'c'; 255], &[b'd'; 256], &[b'e'; 1000], b"fff", b"gggg", b"hhhhh", b"zzzz"].concat()
}

fn small_text() -> Vec<u8> {
    b"hello hello hello
world
".repeat(3)
}

#[test]
fn runs_of_bytes_decode_and_an_empty_stream_is_empty() {
    assert_eq!(decode(RUNS.to_vec()).unwrap(), runs_text());
    assert_eq!(decode(EMPTY.to_vec()).unwrap(), b"");
}

#[test]
fn concatenated_streams_decode_to_the_concatenated_data() {
    let parts: Vec<(&[u8], Vec<u8>)> = vec![
        (SMALL, small_text()),
        (EMPTY, Vec::new()),
        (RUNS, runs_text()),
        (EMPTY, Vec::new()),
        (EMPTY, Vec::new()),
        (MULTI_BLOCK, multi_block_text()),
        (SMALL, small_text()),
        (MULTI_BLOCK, multi_block_text()),
        (EMPTY, Vec::new()),
    ];
    let stream: Vec<u8> = parts.iter().flat_map(|(stream, _)| stream.iter().copied()).collect();
    let expected: Vec<u8> = parts.iter().flat_map(|(_, text)| text.iter().copied()).collect();
    assert_eq!(decode(stream).unwrap(), expected);
}

#[test]
fn an_input_larger_than_the_window_of_the_scanner_decodes() {
    // 40 streams of 27506 bytes: more than the 930720 bytes the scanner looks ahead
    let stream = MULTI_BLOCK.repeat(40);
    assert!(stream.len() > 930_720);
    let text = multi_block_text();
    let mut expected = Vec::new();
    for _ in 0..40 {
        expected.extend_from_slice(&text);
    }
    assert_eq!(decode(stream).unwrap(), expected);
}

#[test]
fn headers_that_are_not_bzip2_are_refused() {
    assert_eq!(error_of(Vec::new()), "failed to read stream header: EOF");
    assert_eq!(error_of(b"BZ".to_vec()), "stream header is too small: 2");
    assert_eq!(error_of(b"XYh9".to_vec()), "wrong file magic: 5859");
    assert_eq!(error_of(b"BZx9".to_vec()), "wrong version: x");
    assert_eq!(error_of(b"BZha".to_vec()), "bad block size: a");
}

/// A source that fails for good after `limit` bytes; every other read is interrupted.
struct Flaky {
    bytes: Cursor<Vec<u8>>,
    limit: usize,
    calls: usize,
}

impl Read for Flaky {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        self.calls += 1;
        if self.calls % 2 == 0 {
            return Err(std::io::ErrorKind::Interrupted.into());
        }
        let position = self.bytes.position() as usize;
        let end = self.limit.min(self.bytes.get_ref().len());
        if position >= end {
            return if position >= self.bytes.get_ref().len() { Ok(0) } else { Err(std::io::Error::other("the source failed")) };
        }
        let take = buffer.len().min(end - position).min(1000);
        self.bytes.read(&mut buffer[..take])
    }
}

#[test]
fn a_source_that_fails_ends_the_stream_with_its_error() {
    let mut stream = SMALL.to_vec();
    stream.extend_from_slice(MULTI_BLOCK);
    for limit in [0usize, 30, 100, 5000] {
        let mut out = Vec::new();
        let result = Bzip2Reader::new(Box::new(Flaky { bytes: Cursor::new(stream.clone()), limit, calls: 0 })).read_to_end(&mut out);
        let error = result.unwrap_err().to_string();
        assert!(error.contains("the source failed"), "{limit}: {error}");
    }
    let mut out = Vec::new();
    let source = Flaky { bytes: Cursor::new(stream.clone()), limit: stream.len(), calls: 0 };
    Bzip2Reader::new(Box::new(source)).read_to_end(&mut out).unwrap();
    assert_eq!(out.len(), small_text().len() + multi_block_text().len());
}

#[test]
fn no_block_magic_within_the_window_is_an_error() {
    let mut stream = b"BZh9".to_vec();
    stream.extend(std::iter::repeat_n(0xaau8, 1_000_000));
    assert_eq!(error_of(stream), "failed to find next block within expected max buffer size of 930720");
}

#[test]
fn streams_that_have_magics_without_blocks_are_errors_and_never_panics() {
    let garbage = |n: usize| (0..n).map(|i| (i * 7 + 3) as u8 | 1).collect::<Vec<u8>>();
    let cases: Vec<(&str, Vec<u8>)> = vec![
        ("two magics in a row", [b"BZh9".to_vec(), BLOCK_MAGIC.to_vec(), BLOCK_MAGIC.to_vec(), garbage(20)].concat()),
        ("a header and a magic without an end of stream", [b"BZh9".to_vec(), BLOCK_MAGIC.to_vec(), garbage(20), b"BZh9".to_vec(), BLOCK_MAGIC.to_vec(), garbage(30)].concat()),
        ("a header and a magic after a short block", [b"BZh9".to_vec(), BLOCK_MAGIC.to_vec(), garbage(2), b"BZh9".to_vec(), BLOCK_MAGIC.to_vec(), garbage(30)].concat()),
        ("only the header", b"BZh9".to_vec()),
        ("a trailer without a block", [b"BZh9".to_vec(), EOS_MAGIC.to_vec(), vec![1, 2, 3, 4]].concat()),
        ("a trailer cut", [b"BZh9".to_vec(), EOS_MAGIC.to_vec()].concat()),
    ];
    for (label, stream) in cases {
        let outcome = decode(stream);
        assert!(outcome.is_err() || outcome.unwrap().is_empty(), "{label}");
    }
}

#[test]
fn a_scanner_that_is_done_or_failed_has_no_more_blocks() {
    let mut scanner = Scanner::new(Cursor::new(SMALL.to_vec()));
    assert!(scanner.scan());
    assert!(!scanner.scan());
    assert!(!scanner.scan());
    let mut failed = Scanner::new(Cursor::new(Vec::<u8>::new()));
    assert!(!failed.scan());
    assert!(!failed.scan());
    assert!(failed.err.is_some());
}

#[test]
fn a_scanner_of_a_stream_of_several_blocks_gives_each_of_them_and_then_none() {
    let mut scanner = Scanner::new(Cursor::new(MULTI_BLOCK.to_vec()));
    let mut blocks = 0;
    while scanner.scan() {
        blocks += 1;
    }
    assert!(blocks >= 2, "{blocks}");
    assert!(!scanner.scan());
}

// ---- the bit search

/// Puts the bits of `bytes` (all of them) at the bit position `at` of a buffer of `len` bytes, the rest zero.
fn place(bytes: &[u8], at: usize, len: usize) -> Vec<u8> {
    let mut buffer = vec![0u8; len];
    for (i, bit) in bytes.iter().flat_map(|byte| (0..8).map(move |k| byte >> (7 - k) & 1)).enumerate() {
        buffer[(at + i) / 8] |= bit << (7 - (at + i) % 8);
    }
    buffer
}

#[test]
fn the_block_magic_is_found_at_every_bit_position() {
    for at in 0..96usize {
        let buffer = place(&BLOCK_MAGIC, at, 20);
        assert_eq!(scan(&buffer), ((at / 8) as i64, (at % 8) as i64), "bit {at}");
    }
    assert_eq!(scan(&[0u8; 40]), (-1, -1));
    assert_eq!(scan(&[0u8; 3]), (-1, -1));
}

#[test]
fn a_part_of_the_block_magic_is_not_the_block_magic() {
    for at in 0..24usize {
        // the first 4 bytes of the magic and then something else; the magic itself comes later
        let mut head = place(&BLOCK_MAGIC[..4], at, 12);
        head.extend_from_slice(&[0x77; 8]);
        assert_eq!(scan(&head), (-1, -1), "bit {at}");
        let mut with_magic = head.clone();
        with_magic.extend_from_slice(&place(&BLOCK_MAGIC, 0, 8));
        assert_eq!(scan(&with_magic), (head.len() as i64, 0), "bit {at}, then the magic");
    }
}

#[test]
fn the_trailer_is_found_at_every_bit_offset() {
    for offset in 0..8usize {
        let mut trailer = EOS_MAGIC.to_vec();
        trailer.extend_from_slice(&[0xde, 0xad, 0xbe, 0xef]);
        // what follows the trailer in the last byte is padding
        let mut buffer = place(&trailer, offset, (offset + 80).div_ceil(8));
        // the bits before the trailer, whatever they are
        if offset > 0 {
            buffer[0] |= 0xffu8 << (8 - offset);
        }
        buffer.splice(0..0, [0x12, 0x34]);
        let (crc, size, bit_offset) = find_trailing_magic_and_crc(&buffer, &EOS_MAGIC);
        assert_eq!((crc, size, bit_offset), (vec![0xde, 0xad, 0xbe, 0xef], 10, offset as i64), "offset {offset}");
    }
    assert_eq!(find_trailing_magic_and_crc(&[0u8; 9], &EOS_MAGIC).1, -1);
    assert_eq!(find_trailing_magic_and_crc(&[0u8; 10], &EOS_MAGIC).1, -1);
    assert_eq!(find_trailing_magic_and_crc(&[0u8; 30], &EOS_MAGIC).1, -1);
}

// ---- the bit writer

fn bits(bytes: &[u8], start: usize, len: usize) -> Vec<bool> {
    (start..start + len).map(|i| bytes[i / 8] >> (7 - i % 8) & 1 == 1).collect()
}

#[test]
fn appended_bits_follow_the_bits_before_them_at_every_alignment() {
    let data: Vec<u8> = (0..8u8).map(|i| i.wrapping_mul(37) ^ 0xa5).collect();
    let prefix = [0xc3u8, 0x5a, 0x96];
    for trailing in 0..8usize {
        for offset in 0..8usize {
            for len in [1usize, 7, 8, 9, 16, 23, 40] {
                let prefix_bits = 16 + trailing;
                let mut writer = BitWriter::new(&prefix[..prefix_bits.div_ceil(8)], prefix_bits);
                writer.append(&data, offset, len);
                let (out, total) = writer.data();
                let mut want = bits(&prefix, 0, prefix_bits);
                want.extend(bits(&data, offset, len));
                assert_eq!(total, prefix_bits + len);
                assert_eq!(bits(&out, 0, total), want, "trailing {trailing}, offset {offset}, {len} bits");
            }
        }
    }
}

#[test]
fn bits_shift_to_the_right_across_bytes() {
    let mut bytes = [0b1000_0001, 0b0000_0011, 0b1000_0000];
    shift_right(&mut bytes);
    assert_eq!(bytes, [0b0100_0000, 0b1000_0001, 0b1100_0000]);
}

// ---- streams that end inside of a byte, a scan that fails after many blocks, what looks like the start of a block

const ODD_EQUAL: &[u8] = include_bytes!("../../../../tests/fixtures/bzip2/odd_equal.bz2");
const ODD_DIFFER: &[u8] = include_bytes!("../../../../tests/fixtures/bzip2/odd_differ.bz2");

// the two streams are periodic texts (of 910 and of 900 bytes) of about 250 KB, in three blocks of 100 KB: the last block
// of each starts inside of a byte, and their end of stream starts at the same bit of its byte or at another one
fn periodic(stream: &[u8], period: usize) -> Vec<u8> {
    let text = decode(stream.to_vec()).unwrap();
    assert!(text.len() > 250_000 && text.len() % period == 0);
    assert!(text.iter().enumerate().all(|(i, byte)| *byte == text[i % period]));
    text
}

#[test]
fn a_stream_whose_last_block_starts_inside_of_a_byte_is_followed_by_the_next_stream() {
    for (stream, period) in [(ODD_EQUAL, 910), (ODD_DIFFER, 900)] {
        let text = periodic(stream, period);
        for (follower, follower_text) in [(SMALL, small_text()), (EMPTY, Vec::new()), (RUNS, runs_text()), (stream, text.clone())] {
            let both = [stream, follower].concat();
            assert_eq!(decode(both).unwrap(), [text.clone(), follower_text].concat(), "period {period}");
        }
    }
}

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
