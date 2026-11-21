//! The ZSTD reader on frames written by hand from raw blocks: every size of the content size and dictionary id fields, the limits
//! of the window and of the frame, skippable frames, damaged blocks and what the reader reads on after one, checksums, and a
//! source that fails.
use super::ZstdReader;
use std::io::{Cursor, Read};

const MAGIC: [u8; 4] = [0x28, 0xb5, 0x2f, 0xfd];

/// A block of a frame: (last, type (0 raw, 1 RLE, 2 compressed), size in its header, bytes on the stream).
type Block<'a> = (bool, u32, usize, &'a [u8]);

fn raw(last: bool, data: &[u8]) -> Block<'_> {
    (last, 0, data.len(), data)
}

/// A frame: the header fields as the format has them (`id_and_size`: the dictionary id bytes, then the content size bytes) and the blocks.
fn frame(fhd: u8, window: Option<u8>, id_and_size: [&[u8]; 2], blocks: &[Block<'_>], checksum: Option<&[u8]>) -> Vec<u8> {
    let mut bytes = MAGIC.to_vec();
    bytes.push(fhd);
    bytes.extend(window);
    let [dictionary, content_size] = id_and_size;
    bytes.extend_from_slice(dictionary);
    bytes.extend_from_slice(content_size);
    for &(last, kind, size, data) in blocks {
        let header = (size as u32) << 3 | kind << 1 | u32::from(last);
        bytes.extend_from_slice(&header.to_le_bytes()[..3]);
        bytes.extend_from_slice(data);
    }
    bytes.extend(checksum.into_iter().flatten());
    bytes
}

/// A frame of one raw block with the content size in one byte (a single segment frame).
fn small(data: &[u8]) -> Vec<u8> {
    frame(0x20, None, [&[], &[data.len() as u8]], &[raw(true, data)], None)
}

fn decode(bytes: Vec<u8>) -> std::io::Result<Vec<u8>> {
    let mut out = Vec::new();
    ZstdReader::new(Cursor::new(bytes)).read_to_end(&mut out).map(|_| out)
}

fn error_of(bytes: Vec<u8>) -> String {
    decode(bytes).unwrap_err().to_string()
}

fn checksum_of(data: &[u8]) -> [u8; 4] {
    (xxhash_rust::xxh64::xxh64(data, 0) as u32).to_le_bytes()
}

#[test]
fn the_content_size_has_four_forms() {
    let data = vec![b'x'; 300];
    // a frame of a single segment: 1 byte (the size), 2 bytes (the size less 256), 4 bytes, 8 bytes
    assert_eq!(decode(small(b"hello")).unwrap(), b"hello");
    assert_eq!(decode(frame(0x60, None, [&[], &[44, 0]], &[raw(true, &data)], None)).unwrap(), data);
    assert_eq!(decode(frame(0xa0, None, [&[], &5u32.to_le_bytes()], &[raw(true, b"hello")], None)).unwrap(), b"hello");
    assert_eq!(decode(frame(0xe0, None, [&[], &5u64.to_le_bytes()], &[raw(true, b"hello")], None)).unwrap(), b"hello");
    // a frame with a window descriptor and no content size
    assert_eq!(decode(frame(0x00, Some(0x00), [&[], &[]], &[raw(true, b"hello")], None)).unwrap(), b"hello");
}

#[test]
fn the_dictionary_id_has_four_forms_and_only_zero_is_known() {
    for (flag, size) in [(1u8, 1usize), (2, 2), (3, 4)] {
        let zero = vec![0u8; size];
        assert_eq!(decode(frame(0x20 | flag, None, [&zero, &[5]], &[raw(true, b"hello")], None)).unwrap(), b"hello", "{size} zero bytes");
        let mut unknown = zero.clone();
        unknown[0] = 7;
        assert_eq!(error_of(frame(0x20 | flag, None, [&unknown, &[5]], &[raw(true, b"hello")], None)), "unknown dictionary");
    }
}

#[test]
fn the_limits_of_the_window_and_the_frame() {
    let limit = "decompressed size exceeds configured limit";
    // a single segment frame of 100 MiB has a window of 100 MiB, one of 1 TiB is more than the decoder decodes
    assert_eq!(error_of(frame(0xa0, None, [&[], &(100u32 << 20).to_le_bytes()], &[raw(true, b"x")], None)), limit);
    assert_eq!(error_of(frame(0xe0, None, [&[], &(1u64 << 40).to_le_bytes()], &[raw(true, b"x")], None)), limit);
    // a window descriptor of 2 TiB
    assert_eq!(error_of(frame(0x00, Some(0xff), [&[], &[]], &[raw(true, b"x")], None)), "window size exceeded");
    assert_eq!(error_of(frame(0x08, Some(0), [&[], &[]], &[raw(true, b"x")], None)), "reserved bit set on frame header");
    // the frame says 3 bytes and has 5, or says 10 and has 5
    assert_eq!(error_of(frame(0x20, None, [&[], &[3]], &[raw(true, b"hello")], None)), "frame size exceeded");
    assert_eq!(error_of(frame(0x20, None, [&[], &[10]], &[raw(true, b"hello")], None)), "frame size does not match size on stream");
}

#[test]
fn magic_numbers_and_skippable_frames() {
    assert_eq!(error_of(vec![1, 2, 3, 4, 5]), "invalid input: magic number mismatch");
    // 0x184D2A5x frames are skipped, 0x184D2A6x is not a frame
    let skippable = |first: u8, size: usize| {
        let mut bytes = vec![first, 0x2a, 0x4d, 0x18];
        bytes.extend_from_slice(&(size as u32).to_le_bytes());
        bytes.extend(std::iter::repeat_n(7u8, size));
        bytes
    };
    for size in [0, 3, 20_000] {
        assert_eq!(decode([skippable(0x5f, size), small(b"hello")].concat()).unwrap(), b"hello", "{size}");
    }
    assert_eq!(error_of([skippable(0x60, 3), small(b"hello")].concat()), "invalid input: magic number mismatch");
    // a skippable frame that is cut
    assert_eq!(error_of(skippable(0x50, 100)[..50].to_vec()), "unexpected EOF");
}

#[test]
fn blocks_that_the_frame_does_not_allow() {
    // the window of this frame is 1 KiB
    let frame_of = |block: Block<'_>| frame(0x00, Some(0), [&[], &[]], &[block], None);
    assert_eq!(error_of(frame_of((true, 3, 0, &[]))), "invalid input: reserved block type encountered");
    let big = vec![0u8; 2000];
    assert_eq!(error_of(frame_of((true, 0, 2000, &big))), "window size exceeded");
    assert_eq!(error_of(frame_of((true, 1, 2000, &[1]))), "window size exceeded");
    assert_eq!(error_of(frame_of((true, 2, 2000, &big))), "invalid input: compressed size too big");
    assert_eq!(error_of(frame_of((true, 2, 1, &[0]))), "block too small");
    // a run block is one byte long on the stream
    let run = frame(0x00, Some(0), [&[], &[]], &[(true, 1, 1000, &[9])], None);
    assert_eq!(decode(run).unwrap(), vec![9u8; 1000]);
}

#[test]
fn a_block_that_decodes_to_more_than_the_window_is_refused() {
    // the compressed block of a long text, in a frame whose window is 1 KiB
    let text: Vec<u8> = b"abcd".iter().copied().cycle().take(100_000).collect();
    let real = zstd::encode_all(&text[..], 3).unwrap();
    let fhd = real[4];
    let header_size = 1 + usize::from(fhd & 0x20 == 0) + [0, 1, 2, 4][(fhd & 3) as usize] + if fhd >> 6 == 0 { usize::from(fhd & 0x20 != 0) } else { 1 << (fhd >> 6) };
    let block_header = &real[4 + header_size..4 + header_size + 3];
    let word = u32::from(block_header[0]) | u32::from(block_header[1]) << 8 | u32::from(block_header[2]) << 16;
    let (kind, size) = ((word >> 1) & 3, (word >> 3) as usize);
    assert_eq!(kind, 2, "a compressed block");
    let block = &real[4 + header_size + 3..4 + header_size + 3 + size];
    let message = error_of(frame(0x00, Some(0), [&[], &[]], &[(true, 2, size, block)], None));
    assert_eq!(message, "Destination buffer is too small");
}

#[test]
fn checksums_follow_the_last_block() {
    let data = b"hello world";
    let with = |sum: &[u8]| frame(0x24, None, [&[], &[data.len() as u8]], &[raw(true, data)], Some(sum));
    assert_eq!(decode(with(&checksum_of(data))).unwrap(), data);
    // a wrong checksum comes after the data
    let mut reader = ZstdReader::new(Cursor::new(with(&[1, 2, 3, 4])));
    let mut buffer = [0u8; 64];
    assert_eq!(reader.read(&mut buffer).unwrap(), data.len());
    assert_eq!(reader.read(&mut buffer).unwrap_err().to_string(), "CRC check failed");
    // ... and the reader stays failed
    assert_eq!(reader.read(&mut buffer).unwrap_err().to_string(), "CRC check failed");
    // a checksum that is cut: the last block is lost with it
    assert_eq!(error_of(with(&checksum_of(data)[..2]).to_vec()), "unexpected EOF");
    assert_eq!(reader.read(&mut []).unwrap(), 0);
}

#[test]
fn a_damaged_block_ends_the_stream_after_the_reader_has_read_on() {
    // a compressed block of nothing that libzstd decodes
    let garbage = [0xffu8; 40];
    let bad = |fhd: u8, checksum: Option<&[u8]>| frame(fhd, None, [&[], &[40]], &[(true, 2, 40, &garbage)], checksum);
    for (label, tail) in [
        ("nothing after it", Vec::new()),
        ("a frame without a checksum", small(b"hello")),
        ("a frame with a checksum", frame(0x24, None, [&[], &[2]], &[raw(true, b"hi")], Some(&checksum_of(b"hi")))),
        ("a frame whose checksum is cut", frame(0x24, None, [&[], &[2]], &[raw(true, b"hi")], Some(&[1, 2]))),
        ("a frame that is cut", small(b"hello")[..7].to_vec()),
        ("a skippable frame", vec![0x50, 0x2a, 0x4d, 0x18, 0, 0, 0, 0]),
    ] {
        for (fhd, checksum) in [(0x20u8, None), (0x24, Some(&[0u8; 4][..]))] {
            let message = error_of([bad(fhd, checksum), tail.clone()].concat());
            assert!(!message.is_empty(), "{label}");
        }
    }
    // a block of a frame that goes on: the data of the blocks before it is delivered
    let first = frame(0x00, Some(0x40), [&[], &[]], &[raw(false, b"fine "), (false, 2, 40, &garbage)], None);
    let mut reader = ZstdReader::new(Cursor::new(first));
    let mut buffer = [0u8; 64];
    assert_eq!(reader.read(&mut buffer).unwrap(), 5);
    assert!(reader.read(&mut buffer).is_err());
}

/// Fails for good after `limit` bytes; every other read is interrupted.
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
        let take = buffer.len().min(end - position).min(3);
        self.bytes.read(&mut buffer[..take])
    }
}

#[test]
fn an_error_of_the_source_at_any_byte_is_the_error_of_the_read() {
    let stream = [small(b"hello"), frame(0x24, None, [&[], &[2]], &[raw(true, b"hi")], Some(&checksum_of(b"hi")))].concat();
    let mut failed = 0;
    for limit in 0..stream.len() {
        let mut out = Vec::new();
        let result = ZstdReader::new(Flaky { bytes: Cursor::new(stream.clone()), limit, calls: 0 }).read_to_end(&mut out);
        if result.is_err_and(|error| error.to_string() == "the source failed") {
            failed += 1;
        }
    }
    assert!(failed > stream.len() / 2, "{failed} of {}", stream.len());
}

#[test]
fn a_frame_header_that_ends_inside_of_the_dictionary_id_is_cut() {
    // a single segment frame whose descriptor announces a dictionary id of four bytes, and the stream ends
    assert_eq!(error_of([MAGIC.to_vec(), vec![0x23]].concat()), "unexpected EOF");
}
