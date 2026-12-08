//! The LZ4 frame reader on the frames the reference test vectors do not have: every kind of damage of a descriptor, a block
//! and a frame, block sizes, legacy frames and their trailer, the dictionary window of dependent blocks, the errors of the
//! source.
use super::codec_robustness_tests::{lz4_decode, lz4_frame, Lz4Block, Lz4Options, LZ4_LEGACY_MAGIC, LZ4_MAGIC};
use super::lz4frame::checksum_zero;
use super::Lz4Reader;
use std::io::{Cursor, Read};

const BLOCK_64K: usize = 64 << 10;

/// The start of a frame: the magic, the descriptor with the content size and the dictionary id when given, its checksum.
fn header(flags: u8, block_descriptor: u8, content_size: Option<u64>, dictionary: Option<u32>) -> Vec<u8> {
    let mut descriptor = vec![flags, block_descriptor];
    if let Some(size) = content_size {
        descriptor.extend_from_slice(&size.to_le_bytes());
    }
    if let Some(id) = dictionary {
        descriptor.extend_from_slice(&id.to_le_bytes());
    }
    let mut frame = LZ4_MAGIC.to_le_bytes().to_vec();
    frame.extend_from_slice(&descriptor);
    frame.push((checksum_zero(&descriptor) >> 8) as u8);
    frame
}

fn raw_block(data: &[u8]) -> Vec<u8> {
    let mut block = (data.len() as u32 | 0x8000_0000).to_le_bytes().to_vec();
    block.extend_from_slice(data);
    block
}

fn compressed_block(data: &[u8]) -> Vec<u8> {
    let mut block = (data.len() as u32).to_le_bytes().to_vec();
    block.extend_from_slice(data);
    block
}

fn error_of(bytes: Vec<u8>) -> String {
    lz4_decode(bytes).unwrap_err().to_string()
}

const INDEPENDENT: Lz4Options = Lz4Options { independent: true, block_checksum: false, content_checksum: false, content_size: false };
const DEPENDENT: Lz4Options = Lz4Options { independent: false, block_checksum: false, content_checksum: true, content_size: true };

#[test]
fn a_descriptor_with_an_unsupported_feature_is_refused_and_the_reader_stays_failed() {
    assert!(error_of(header(0b1000_0000, 0x40, None, None)).ends_with("invalid or unsupported frame descriptor: version 2"));
    assert!(error_of(header(0b0110_0010, 0x40, None, None)).ends_with("reserved bits 0x0002 set"));
    assert!(error_of(header(0b0110_0001, 0x40, None, Some(0xdead_beef))).ends_with("dictionary ID 0xdeadbeef"));
    for block_descriptor in [0x00, 0x30, 0x40 | 1] {
        let message = error_of(header(0b0110_0000, block_descriptor, None, None));
        assert!(message.contains("invalid") && (message.ends_with("block size") || message.contains("reserved bits")), "{message}");
    }
    // the reader that failed to start says why on every later read, in the words of the state machine
    let mut reader = Lz4Reader::new(Cursor::new(vec![0u8; 8]));
    let mut buffer = [0u8; 16];
    assert!(reader.read(&mut buffer).unwrap_err().to_string().contains("bad magic number"));
    assert!(reader.read(&mut buffer).unwrap_err().to_string().starts_with("newState: "));
}

#[test]
fn every_block_size_of_the_descriptor_reads_a_frame() {
    for (code, size) in [(4u8, 64usize << 10), (5, 256 << 10), (6, 1 << 20), (7, 4 << 20)] {
        let mut frame = header(0b0110_0000, code << 4, None, None);
        frame.extend_from_slice(&raw_block(b"hi"));
        frame.extend_from_slice(&0u32.to_le_bytes());
        assert_eq!(lz4_decode(frame).unwrap(), b"hi", "block size {size}");
    }
}

#[test]
fn a_block_larger_than_the_frame_allows_is_refused() {
    let mut frame = header(0b0110_0000, 4 << 4, None, None);
    frame.extend_from_slice(&((BLOCK_64K + 1) as u32).to_le_bytes());
    assert!(error_of(frame).ends_with("lz4: invalid block size"));
}

#[test]
fn compressed_blocks_that_overrun_or_point_outside_are_refused() {
    let invalid = "lz4: invalid source or destination buffer too short";
    let frame_of = |options: &Lz4Options, blocks: &[Vec<u8>]| {
        let mut frame = header(0b0100_0000 | u8::from(options.independent) << 5, 4 << 4, None, None);
        for block in blocks {
            frame.extend_from_slice(&compressed_block(block));
        }
        frame.extend_from_slice(&0u32.to_le_bytes());
        frame
    };
    let near_full = || Lz4Block::new().sequence(&[], b"a", 1, BLOCK_64K - 2);
    // a literal run past the end of the block of the frame
    assert!(error_of(frame_of(&INDEPENDENT, &[near_full().finish(b"xx").0])).ends_with(invalid));
    // a match past the end of the block of the frame
    assert!(error_of(frame_of(&INDEPENDENT, &[near_full().sequence(&[], b"", 1, 10).finish(b"").0])).ends_with(invalid));
    // a match that starts before the start of what there is
    let (first, _) = Lz4Block::new().finish(b"abc");
    assert!(error_of(frame_of(&DEPENDENT, &[first.clone(), vec![0x00, 10, 0]])).ends_with(invalid));
    assert!(error_of(frame_of(&INDEPENDENT, &[vec![0x10, b'a', 10, 0]])).ends_with(invalid));
    // a match whose length goes on in a byte that is not there
    assert!(error_of(frame_of(&INDEPENDENT, &[vec![0x0f, 1, 0]])).ends_with(invalid));
    // a match with the offset zero
    assert!(error_of(frame_of(&INDEPENDENT, &[vec![0x10, b'a', 0, 0]])).ends_with(invalid));
    let frame = frame_of(&INDEPENDENT, &[vec![0x10, b'a', 0, 0]]);
    let mut reader = Lz4Reader::new(Cursor::new(frame));
    let mut destination = vec![0; BLOCK_64K];
    assert!(reader.read(&mut destination).unwrap_err().to_string().ends_with(invalid));
    // a block that ends where the offset of a match starts
    assert!(error_of(frame_of(&INDEPENDENT, &[vec![0x11, b'a']])).ends_with(invalid));
    assert!(error_of(frame_of(&INDEPENDENT, &[vec![0x11, b'a', 1]])).ends_with(invalid));
}

#[test]
fn a_block_that_ends_with_a_match_and_one_that_starts_in_the_dictionary_decode() {
    let ends_with_match = vec![0x10, b'a', 1, 0];
    let mut frame = header(0b0110_0000, 4 << 4, None, None);
    frame.extend_from_slice(&compressed_block(&ends_with_match));
    frame.extend_from_slice(&0u32.to_le_bytes());
    assert_eq!(lz4_decode(frame).unwrap(), b"aaaaa");

    // the second block copies 5 bytes from 3 bytes back: 3 of them are in the dictionary, 2 are its own
    let (first, first_out) = Lz4Block::new().finish(b"abcdefgh");
    let mut frame = header(0b0100_0000, 4 << 4, None, None);
    frame.extend_from_slice(&compressed_block(&first));
    frame.extend_from_slice(&compressed_block(&[0x01, 3, 0]));
    frame.extend_from_slice(&0u32.to_le_bytes());
    let mut expected = first_out;
    expected.extend_from_slice(b"fghfg");
    assert_eq!(lz4_decode(frame).unwrap(), expected);
}

#[test]
fn the_dictionary_of_dependent_blocks_keeps_the_last_64_kib() {
    let big = || Lz4Block::new().sequence(&[], b"a", 1, BLOCK_64K - 2).finish(b"b");
    let (first, first_out) = big();
    let (second, second_out) = big();
    let (third, third_out) = big();
    let (small, small_out) = Lz4Block::new().finish(b"0123456789");
    let mut blocks = vec![(true, first), (true, second), (true, small.clone())];
    let mut original: Vec<u8> = [first_out.clone(), second_out.clone(), small_out.clone()].concat();
    assert_eq!(lz4_decode(lz4_frame(&DEPENDENT, &blocks, &original)).unwrap(), original, "a small block after 128 KiB");
    blocks = vec![(true, big().0), (true, big().0), (true, third), (true, small)];
    original = [first_out, second_out, third_out, small_out].concat();
    assert_eq!(lz4_decode(lz4_frame(&DEPENDENT, &blocks, &original)).unwrap(), original, "a full block after 128 KiB");
}

#[test]
fn a_content_size_that_is_not_the_size_of_the_content_is_refused() {
    let (block, _) = Lz4Block::new().finish(b"hello");
    let options = Lz4Options { independent: true, block_checksum: false, content_checksum: false, content_size: true };
    let frame = lz4_frame(&options, &[(true, block)], b"hel");
    assert!(error_of(frame).ends_with("lz4: content size mismatch: got 5; expected 3"));
}

#[test]
fn legacy_frames_follow_each_other_and_the_kernel_trailer_ends_them() {
    let (first, first_out) = Lz4Block::new().finish(b"123456789");
    let (second, second_out) = Lz4Block::new().finish(b"abcdefgh");
    let (longer, longer_out) = Lz4Block::new().finish(b"abcdefghijk");
    assert_eq!((first.len(), first_out.len(), second.len(), longer.len()), (10, 9, 9, 12));
    let magic = LZ4_LEGACY_MAGIC.to_le_bytes();

    // two legacy frames in a row
    let frames = [magic.to_vec(), compressed_block(&first), magic.to_vec(), compressed_block(&longer)].concat();
    assert_eq!(lz4_decode(frames).unwrap(), [first_out.clone(), longer_out].concat());
    // a block as long as the bytes so far has its first byte read to tell it from the trailer
    let same_size = [magic.to_vec(), compressed_block(&first), compressed_block(&second)].concat();
    assert_eq!(lz4_decode(same_size).unwrap(), [first_out.clone(), second_out].concat());
    // ... and the trailer is that size with nothing after it
    let trailer = [magic.to_vec(), compressed_block(&first), 9u32.to_le_bytes().to_vec()].concat();
    assert_eq!(lz4_decode(trailer).unwrap(), first_out);
    // a size of zero at the start is not a block
    let empty = [magic.to_vec(), 0u32.to_le_bytes().to_vec(), vec![0x55]].concat();
    assert!(error_of(empty).ends_with("lz4: invalid block size"));
}

#[test]
fn an_uncompressed_legacy_block_of_more_than_8_mib_is_refused() {
    let size = (8usize << 20) + 1;
    let mut frame = LZ4_LEGACY_MAGIC.to_le_bytes().to_vec();
    frame.extend_from_slice(&(size as u32 | 0x8000_0000).to_le_bytes());
    frame.resize(frame.len() + size, b'x');
    assert!(error_of(frame).ends_with("lz4: invalid source or destination buffer too short"));
}

/// A source that is interrupted once, serves its bytes, and then fails (or ends when it `ends_cleanly`).
struct Flaky {
    bytes: Cursor<Vec<u8>>,
    interrupted: bool,
    ends_cleanly: bool,
}

impl Read for Flaky {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        if !std::mem::replace(&mut self.interrupted, true) {
            return Err(std::io::ErrorKind::Interrupted.into());
        }
        match self.bytes.read(buffer)? {
            0 if !self.ends_cleanly => Err(std::io::Error::other("the source broke")),
            n => Ok(n),
        }
    }
}

#[test]
fn an_error_of_the_source_is_the_error_of_the_read() {
    let flaky = |bytes: Vec<u8>| Lz4Reader::new(Flaky { bytes: Cursor::new(bytes), interrupted: false, ends_cleanly: false });
    let read_all = |mut reader: Lz4Reader| {
        let mut out = Vec::new();
        reader.read_to_end(&mut out).map(|_| out)
    };
    // after a block: the next size cannot be read
    let mut frame = header(0b0110_0000, 4 << 4, None, None);
    frame.extend_from_slice(&raw_block(b"ok"));
    assert_eq!(read_all(flaky(frame)).unwrap_err().to_string(), "the source broke");
    // after a size in a legacy frame that could be the trailer
    let (first, _) = Lz4Block::new().finish(b"123456789");
    let legacy = [LZ4_LEGACY_MAGIC.to_le_bytes().to_vec(), compressed_block(&first), 9u32.to_le_bytes().to_vec()].concat();
    assert_eq!(read_all(flaky(legacy)).unwrap_err().to_string(), "the source broke");
}

#[test]
fn a_source_that_ends_before_or_inside_of_the_magic_ends_the_stream_or_is_cut() {
    let ends = |bytes: Vec<u8>| {
        let mut out = Vec::new();
        Lz4Reader::new(Flaky { bytes: Cursor::new(bytes), interrupted: false, ends_cleanly: true }).read_to_end(&mut out).map(|_| out)
    };
    assert_eq!(ends(Vec::new()).unwrap(), b"");
    assert_eq!(ends(LZ4_MAGIC.to_le_bytes()[..2].to_vec()).unwrap_err().kind(), std::io::ErrorKind::UnexpectedEof);
    // the trailer of the kernel format: the size of the data so far where the next block would start
    let (first, first_out) = Lz4Block::new().finish(b"123456789");
    let legacy = [LZ4_LEGACY_MAGIC.to_le_bytes().to_vec(), compressed_block(&first), 9u32.to_le_bytes().to_vec()].concat();
    assert_eq!(ends(legacy).unwrap(), first_out);
    // a block whose size is the size of the data so far, and one byte more: it is a block and not the trailer
    let (second, second_out) = Lz4Block::new().finish(b"abcdefgh");
    assert_eq!(second.len(), 9);
    let nine = [LZ4_LEGACY_MAGIC.to_le_bytes().to_vec(), compressed_block(&first), compressed_block(&second)].concat();
    assert_eq!(ends(nine).unwrap(), [first_out.clone(), second_out.clone()].concat());
    // frames one after the other
    let magic = LZ4_LEGACY_MAGIC.to_le_bytes().to_vec();
    let frames = [magic.clone(), compressed_block(&first), magic.clone(), compressed_block(&second)].concat();
    assert_eq!(ends(frames).unwrap(), [first_out, second_out].concat());
}

#[test]
fn a_legacy_frame_that_ends_with_the_start_of_another_one_ends_the_stream() {
    let (first, first_out) = Lz4Block::new().finish(b"123456789");
    let magic = LZ4_LEGACY_MAGIC.to_le_bytes().to_vec();
    let legacy = [magic.clone(), compressed_block(&first), magic].concat();
    assert_eq!(lz4_decode(legacy).unwrap(), first_out);
}
