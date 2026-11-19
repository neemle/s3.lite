//! The gzip reader and its deflate decoder on what the Go vectors do not have: streams of several windows and blocks (matches
//! across the end of the window, stored blocks longer than it, more than the blocks the reader runs ahead), a distance tree
//! without codes, a code that is not there, the header checksum, a source that fails or is interrupted, and the ways
//! of reading a gzip reader.
use super::gzip_new_reader;
use flate2::write::{DeflateEncoder, GzEncoder};
use flate2::Compression;
use std::io::{Cursor, Read, Write};

fn gzip(level: Compression, data: &[u8]) -> Vec<u8> {
    let mut encoder = GzEncoder::new(Vec::new(), level);
    encoder.write_all(data).unwrap();
    encoder.finish().unwrap()
}

fn decode(stream: Vec<u8>) -> std::io::Result<Vec<u8>> {
    let mut out = Vec::new();
    match gzip_new_reader(Box::new(Cursor::new(stream))) {
        Ok(mut reader) => reader.read_to_end(&mut out).map(|_| out),
        Err(error) => Err(error.into_io()),
    }
}

/// xorshift64
fn noise(len: usize, alphabet: u64, seed: u64) -> Vec<u8> {
    let mut state = seed;
    (0..len)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state % alphabet) as u8
        })
        .collect()
}

#[test]
fn streams_of_many_windows_and_blocks_decode() {
    let random = noise(200_000, 256, 1);
    let random_large = noise(3 << 20, 256, 9);
    let letters: Vec<u8> = noise(300_000, 20, 2).iter().map(|byte| b'a' + byte).collect();
    // a match of 258 bytes that starts 30000 bytes back, again and again: some of them cross the end of the window
    let period = noise(30_000, 256, 3);
    let repeated: Vec<u8> = period.iter().copied().cycle().take(30_000 * 40).collect();
    let text: Vec<u8> = (0..250_000).flat_map(|row| format!("row {row} value {} text\n", row * 37 % 101).into_bytes()).take(5 << 20).collect();
    let cases: Vec<(&str, Compression, &Vec<u8>)> = vec![
        ("random, stored", Compression::none(), &random),
        ("random, default", Compression::default(), &random),
        ("random of 3 MiB, stored", Compression::none(), &random_large),
        ("letters, default", Compression::default(), &letters),
        ("letters, fast", Compression::fast(), &letters),
        ("repeated, best", Compression::best(), &repeated),
        ("repeated, fast", Compression::fast(), &repeated),
        ("text of 5 MiB, fast", Compression::fast(), &text),
    ];
    for (label, level, data) in cases {
        assert!(decode(gzip(level, data)).unwrap() == **data, "{label}");
    }
}

// ---- a deflate stream written by hand

struct Bits {
    bytes: Vec<u8>,
    accumulator: u64,
    count: u32,
}

impl Bits {
    fn new() -> Bits {
        Bits { bytes: Vec::new(), accumulator: 0, count: 0 }
    }

    fn put(&mut self, value: u32, n: u32) {
        self.accumulator |= (value as u64) << self.count;
        self.count += n;
        while self.count >= 8 {
            self.bytes.push(self.accumulator as u8);
            self.accumulator >>= 8;
            self.count -= 8;
        }
    }

    /// A Huffman code goes out with its most significant bit first.
    fn code(&mut self, code: u32, length: u32) {
        let reversed = (0..length).fold(0, |reversed, i| reversed | ((code >> i) & 1) << (length - 1 - i));
        self.put(reversed, length);
    }

    fn finish(mut self) -> Vec<u8> {
        if self.count > 0 {
            self.bytes.push(self.accumulator as u8);
        }
        self.bytes
    }
}

/// The canonical codes of RFC 1951 for the lengths.
fn canonical(lengths: &[u32]) -> Vec<u32> {
    let max = *lengths.iter().max().unwrap();
    let mut count = vec![0u32; max as usize + 1];
    for &length in lengths.iter().filter(|length| **length > 0) {
        count[length as usize] += 1;
    }
    let (mut next, mut code) = (vec![0u32; max as usize + 1], 0u32);
    for bits in 1..=max as usize {
        code = (code + count[bits - 1]) << 1;
        next[bits] = code;
    }
    lengths
        .iter()
        .map(|&length| {
            if length == 0 {
                return 0;
            }
            next[length as usize] += 1;
            next[length as usize] - 1
        })
        .collect()
}

/// The header of a dynamic block whose code lengths are 0 to 3; returns the codes of the literals and of the distances.
fn dynamic_header(bits: &mut Bits, last: bool, literal_lengths: &[u32], distance_lengths: &[u32]) -> (Vec<u32>, Vec<u32>) {
    bits.put(u32::from(last), 1);
    bits.put(2, 2);
    bits.put(literal_lengths.len() as u32 - 257, 5);
    bits.put(distance_lengths.len() as u32 - 1, 5);
    bits.put(14, 4);
    // the code length code: the lengths 0 to 3 have the codes 00 to 11
    for symbol in [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1] {
        bits.put(if symbol <= 3 { 2 } else { 0 }, 3);
    }
    for &length in literal_lengths.iter().chain(distance_lengths) {
        bits.code(length, 2);
    }
    let codes = |lengths: &[u32]| if lengths.iter().any(|length| *length > 0) { canonical(lengths) } else { vec![0; lengths.len()] };
    (codes(literal_lengths), codes(distance_lengths))
}

fn member(deflate: Vec<u8>, content: &[u8]) -> Vec<u8> {
    let mut crc = flate2::Crc::new();
    crc.update(content);
    let mut stream = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 0xff];
    stream.extend_from_slice(&deflate);
    stream.extend_from_slice(&crc.sum().to_le_bytes());
    stream.extend_from_slice(&(content.len() as u32).to_le_bytes());
    stream
}

#[test]
fn a_dynamic_block_without_distance_codes_is_all_literals() {
    let mut lengths = vec![0u32; 257];
    lengths[97] = 1;
    lengths[256] = 1;
    let mut bits = Bits::new();
    let (literals, _) = dynamic_header(&mut bits, true, &lengths, &[0]);
    for _ in 0..3 {
        bits.code(literals[97], 1);
    }
    bits.code(literals[256], 1);
    assert_eq!(decode(member(bits.finish(), b"aaa")).unwrap(), b"aaa");
}

#[test]
fn a_distance_code_that_does_not_exist_is_corrupt_input() {
    // the only distance code is the bit 0: the bit 1 is nothing
    let mut lengths = vec![0u32; 258];
    lengths[97] = 1;
    lengths[256] = 2;
    lengths[257] = 2;
    let mut bits = Bits::new();
    let (literals, _) = dynamic_header(&mut bits, true, &lengths, &[1]);
    bits.code(literals[97], 1);
    bits.code(literals[257], 2);
    bits.put(1, 1);
    bits.put(0, 16);
    let error = decode(member(bits.finish(), b"a")).unwrap_err();
    assert!(error.to_string().starts_with("flate: corrupt input before offset"), "{error}");
}

// ---- the header checksum

#[test]
fn the_header_checksum_of_a_gzip_member_is_checked() {
    let mut encoder = DeflateEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(b"checked").unwrap();
    let deflate = encoder.finish().unwrap();
    let mut crc = flate2::Crc::new();
    crc.update(b"checked");
    let build = |header_crc: u16| {
        let fixed = [0x1f, 0x8b, 8, 2, 0, 0, 0, 0, 0, 0xff];
        let mut stream = fixed.to_vec();
        stream.extend_from_slice(&header_crc.to_le_bytes());
        stream.extend_from_slice(&deflate);
        stream.extend_from_slice(&crc.sum().to_le_bytes());
        stream.extend_from_slice(&7u32.to_le_bytes());
        stream
    };
    let mut header = flate2::Crc::new();
    header.update(&[0x1f, 0x8b, 8, 2, 0, 0, 0, 0, 0, 0xff]);
    let good = (header.sum() & 0xFFFF) as u16;
    assert_eq!(decode(build(good)).unwrap(), b"checked");
    assert_eq!(decode(build(good ^ 1)).unwrap_err().to_string(), "gzip: invalid header");
}

// ---- the ways of reading

#[test]
fn a_gzip_reader_reads_in_small_pieces_empty_buffers_and_after_its_end() {
    let data = noise(300, 26, 5);
    let mut reader = gzip_new_reader(Box::new(Cursor::new(gzip(Compression::default(), &data)))).unwrap();
    assert_eq!(reader.read(&mut []).unwrap(), 0);
    let mut out = Vec::new();
    let mut piece = [0u8; 7];
    loop {
        match reader.read(&mut piece).unwrap() {
            0 => break,
            n => out.extend_from_slice(&piece[..n]),
        }
    }
    assert_eq!(out, data);
    assert_eq!(reader.read(&mut piece).unwrap(), 0);
    assert_eq!(reader.read(&mut piece).unwrap(), 0);
}

#[test]
fn a_gzip_reader_that_failed_fails_again() {
    let mut stream = gzip(Compression::default(), &noise(300, 26, 6));
    let end = stream.len();
    stream[end - 6] ^= 0xff;
    let mut reader = gzip_new_reader(Box::new(Cursor::new(stream))).unwrap();
    let mut out = Vec::new();
    let first = reader.read_to_end(&mut out).unwrap_err().to_string();
    assert_eq!(first, "gzip: invalid checksum");
    let mut piece = [0u8; 16];
    assert_eq!(reader.read(&mut piece).unwrap_err().to_string(), first);
}

// ---- a source that fails

/// Interrupts every third read and fails for good after `limit` bytes.
struct Flaky {
    bytes: Cursor<Vec<u8>>,
    limit: usize,
    calls: usize,
}

impl Read for Flaky {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        self.calls += 1;
        if self.calls % 3 == 0 {
            return Err(std::io::ErrorKind::Interrupted.into());
        }
        let position = self.bytes.position() as usize;
        let left = self.limit.min(self.bytes.get_ref().len()).saturating_sub(position);
        if left == 0 {
            // the end of the bytes is the end of the source; a limit before it is a failure
            return if position >= self.bytes.get_ref().len() { Ok(0) } else { Err(std::io::Error::other("the source failed")) };
        }
        let take = buffer.len().min(left).min(5);
        self.bytes.read(&mut buffer[..take])
    }
}

#[test]
fn an_error_of_the_source_at_any_byte_is_the_error_of_the_read() {
    // two members: a stored block and a compressed one
    let mut stream = gzip(Compression::none(), &noise(200, 256, 7));
    stream.extend_from_slice(&gzip(Compression::default(), b"some text some text some text\n"));
    let mut failed = 0;
    for limit in 0..stream.len() {
        let source = Flaky { bytes: Cursor::new(stream.clone()), limit, calls: 0 };
        let mut out = Vec::new();
        let result = match gzip_new_reader(Box::new(source)) {
            Ok(mut reader) => reader.read_to_end(&mut out).map(|_| ()),
            Err(error) => Err(error.into_io()),
        };
        if result.is_err_and(|error| error.to_string() == "the source failed") {
            failed += 1;
        }
    }
    assert!(failed > stream.len() / 2, "{failed} of {}", stream.len());
    let source = Flaky { bytes: Cursor::new(stream.clone()), limit: stream.len(), calls: 0 };
    let mut out = Vec::new();
    gzip_new_reader(Box::new(source)).unwrap().read_to_end(&mut out).unwrap();
    assert_eq!(out.len(), 200 + 30);
}

#[test]
fn a_stream_with_sync_flushes_decodes_with_the_block_boundaries_inside_of_its_chunks() {
    // a flush ends a chunk of the window early: the chunks no longer end where the blocks of the reader do
    let data = noise(2_500_000, 256, 7);
    let mut encoder = GzEncoder::new(Vec::new(), Compression::fast());
    encoder.write_all(&data[..100_000]).unwrap();
    encoder.flush().unwrap();
    encoder.write_all(&data[100_000..]).unwrap();
    assert!(decode(encoder.finish().unwrap()).unwrap() == data);
}

#[test]
fn the_decoder_gives_what_a_small_buffer_takes_and_the_end_with_the_last_of_it() {
    use super::flate::{Br, FErr, Inflate};
    let data = noise(100_000, 256, 5);
    let mut encoder = DeflateEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(&data).unwrap();
    let mut reader: Br = std::io::BufReader::new(Box::new(Cursor::new(encoder.finish().unwrap())));
    let mut inflate = Inflate::new();
    let (mut out, mut piece) = (Vec::new(), [0u8; 1000]);
    let error = loop {
        let (n, error) = inflate.read(&mut reader, &mut piece);
        out.extend_from_slice(&piece[..n]);
        if let Some(error) = error {
            break error;
        }
    };
    assert_eq!(error, FErr::Eof);
    assert!(out == data);
}
