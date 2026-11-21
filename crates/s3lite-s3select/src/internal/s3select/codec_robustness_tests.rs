//! The decompressors on streams of every shape they accept, and on every single-bit damage and every cut of them: a damaged
//! stream never panics, never hangs, and when it still decodes it gives back the original data (the formats carry
//! checksums), and the shapes the Go test vectors do not have (blocks that depend on each other, legacy and skippable
//! LZ4 frames, a block magic inside a BZIP2 block, ...) decode to what they were made from.
use super::lz4frame::checksum_zero;
use super::{gzip_new_reader, Bzip2Reader, Lz4Reader, ZstdReader};
use std::io::{Cursor, Read, Write};

type Decode<'a> = &'a dyn Fn(Vec<u8>) -> std::io::Result<Vec<u8>>;

pub(super) fn read_all(mut reader: impl Read) -> std::io::Result<Vec<u8>> {
    let mut out = Vec::new();
    reader.read_to_end(&mut out)?;
    Ok(out)
}

/// The stream decodes to `original`; every one-bit change and every cut of it ends in an error or, when the change does not
/// matter, in the original again (`integrity`: the format checks what it decoded).
fn check_robust(label: &str, valid: &[u8], original: &[u8], decode: Decode<'_>, integrity: bool) {
    assert_eq!(decode(valid.to_vec()).unwrap(), original, "{label}: the undamaged stream");
    let mut changed_silently = Vec::new();
    for position in 0..valid.len() {
        for bit in 0..8 {
            let mut damaged = valid.to_vec();
            damaged[position] ^= 1 << bit;
            if let Ok(out) = decode(damaged)
                && integrity
                && out != original
            {
                changed_silently.push((position, bit));
            }
        }
    }
    for cut in 0..valid.len() {
        let _ = decode(valid[..cut].to_vec());
    }
    let mut padded = valid.to_vec();
    padded.extend_from_slice(&[0u8; 16]);
    let _ = decode(padded);
    assert!(changed_silently.is_empty(), "{label}: damaged streams that decode to other data: {changed_silently:?}");
}

fn text(rows: usize) -> Vec<u8> {
    (0..rows).map(|row| format!("row {row} value {} text\n", row * 37 % 101)).collect::<String>().into_bytes()
}

// ---- gzip

fn gzip_decode(bytes: Vec<u8>) -> std::io::Result<Vec<u8>> {
    match gzip_new_reader(Box::new(Cursor::new(bytes))) {
        Ok(reader) => read_all(reader),
        Err(error) => Err(error.into_io()),
    }
}

fn gzip(builder: flate2::GzBuilder, level: flate2::Compression, data: &[u8]) -> Vec<u8> {
    let mut encoder = builder.write(Vec::new(), level);
    encoder.write_all(data).unwrap();
    encoder.finish().unwrap()
}

#[test]
fn gzip_streams_of_every_shape() {
    let data = text(40);
    let shapes = [
        ("fast", gzip(flate2::GzBuilder::new(), flate2::Compression::fast(), &data)),
        ("best", gzip(flate2::GzBuilder::new(), flate2::Compression::best(), &data)),
        ("stored", gzip(flate2::GzBuilder::new(), flate2::Compression::none(), &data)),
        (
            "header fields",
            gzip(flate2::GzBuilder::new().filename("rows.txt").comment("a comment").extra(vec![1, 2, 3, 4]), flate2::Compression::default(), &data),
        ),
    ];
    for (label, stream) in &shapes {
        check_robust(&format!("gzip {label}"), stream, &data, &gzip_decode, true);
    }
    let mut members = shapes[0].1.clone();
    members.extend_from_slice(&shapes[1].1);
    let both: Vec<u8> = data.iter().chain(data.iter()).copied().collect();
    check_robust("gzip two members", &members, &both, &gzip_decode, true);
}

// ---- zstd

fn zstd_decode(bytes: Vec<u8>) -> std::io::Result<Vec<u8>> {
    read_all(ZstdReader::new(Cursor::new(bytes)))
}

fn zstd_with_checksum(data: &[u8], level: i32) -> Vec<u8> {
    let mut encoder = zstd::stream::write::Encoder::new(Vec::new(), level).unwrap();
    encoder.include_checksum(true).unwrap();
    encoder.write_all(data).unwrap();
    encoder.finish().unwrap()
}

#[test]
fn zstd_frames_of_every_shape() {
    let data = text(60);
    let mut noise = Vec::new();
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    for _ in 0..300 {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        noise.push(state as u8);
    }
    let run = vec![b'a'; 3000];
    let shapes: Vec<(&str, Vec<u8>, Vec<u8>, bool)> = vec![
        ("text fast", zstd::encode_all(&data[..], 1).unwrap(), data.clone(), false),
        ("text best", zstd::encode_all(&data[..], 19).unwrap(), data.clone(), false),
        ("text checksummed", zstd_with_checksum(&data, 3), data.clone(), true),
        ("noise (raw block)", zstd::encode_all(&noise[..], 3).unwrap(), noise.clone(), false),
        ("one byte repeated (RLE block)", zstd::encode_all(&run[..], 3).unwrap(), run.clone(), false),
        ("empty", zstd::encode_all(&b""[..], 3).unwrap(), Vec::new(), false),
    ];
    for (label, stream, original, integrity) in &shapes {
        check_robust(&format!("zstd {label}"), stream, original, &zstd_decode, *integrity);
    }
    let mut frames = shapes[0].1.clone();
    frames.extend_from_slice(&shapes[2].1);
    let both: Vec<u8> = data.iter().chain(data.iter()).copied().collect();
    check_robust("zstd two frames", &frames, &both, &zstd_decode, false);
}

// ---- lz4

pub(super) const LZ4_MAGIC: u32 = 0x184D_2204;
pub(super) const LZ4_LEGACY_MAGIC: u32 = 0x184C_2102;
pub(super) const LZ4_SKIPPABLE_MAGIC: u32 = 0x184D_2A50;

fn lz4_length_extension(out: &mut Vec<u8>, length: usize) {
    if length >= 15 {
        let mut rest = length - 15;
        while rest >= 255 {
            out.push(255);
            rest -= 255;
        }
        out.push(rest as u8);
    }
}

/// An LZ4 block under construction: its bytes and what it decodes to.
pub(super) struct Lz4Block {
    pub(super) bytes: Vec<u8>,
    pub(super) produced: Vec<u8>,
}

impl Lz4Block {
    pub(super) fn new() -> Self {
        Lz4Block { bytes: Vec::new(), produced: Vec::new() }
    }

    /// `literals`, then `length` bytes copied from `offset` bytes back (the bytes before this block are `history`).
    pub(super) fn sequence(mut self, history: &[u8], literals: &[u8], offset: usize, length: usize) -> Self {
        self.bytes.push((literals.len().min(15) as u8) << 4 | (length - 4).min(15) as u8);
        lz4_length_extension(&mut self.bytes, literals.len());
        self.bytes.extend_from_slice(literals);
        self.produced.extend_from_slice(literals);
        self.bytes.extend_from_slice(&(offset as u16).to_le_bytes());
        lz4_length_extension(&mut self.bytes, length - 4);
        for _ in 0..length {
            let source = history.len() + self.produced.len() - offset;
            let byte = if source < history.len() { history[source] } else { self.produced[source - history.len()] };
            self.produced.push(byte);
        }
        self
    }

    /// The closing sequence: literals only. Returns (block, what it decodes to).
    pub(super) fn finish(mut self, literals: &[u8]) -> (Vec<u8>, Vec<u8>) {
        self.bytes.push((literals.len().min(15) as u8) << 4);
        lz4_length_extension(&mut self.bytes, literals.len());
        self.bytes.extend_from_slice(literals);
        self.produced.extend_from_slice(literals);
        (self.bytes, self.produced)
    }
}

pub(super) struct Lz4Options {
    pub(super) independent: bool,
    pub(super) block_checksum: bool,
    pub(super) content_checksum: bool,
    pub(super) content_size: bool,
}

/// A frame of the given blocks, each (is it compressed, its bytes).
pub(super) fn lz4_frame(options: &Lz4Options, blocks: &[(bool, Vec<u8>)], original: &[u8]) -> Vec<u8> {
    let flags = 0b0100_0000
        | u8::from(options.independent) << 5
        | u8::from(options.block_checksum) << 4
        | u8::from(options.content_size) << 3
        | u8::from(options.content_checksum) << 2;
    let mut descriptor = vec![flags, 4 << 4];
    if options.content_size {
        descriptor.extend_from_slice(&(original.len() as u64).to_le_bytes());
    }
    let mut frame = LZ4_MAGIC.to_le_bytes().to_vec();
    frame.extend_from_slice(&descriptor);
    frame.push((checksum_zero(&descriptor) >> 8) as u8);
    for (compressed, data) in blocks {
        let size = data.len() as u32 | if *compressed { 0 } else { 0x8000_0000 };
        frame.extend_from_slice(&size.to_le_bytes());
        frame.extend_from_slice(data);
        if options.block_checksum {
            frame.extend_from_slice(&checksum_zero(data).to_le_bytes());
        }
    }
    frame.extend_from_slice(&0u32.to_le_bytes());
    if options.content_checksum {
        frame.extend_from_slice(&checksum_zero(original).to_le_bytes());
    }
    frame
}

pub(super) fn lz4_decode(bytes: Vec<u8>) -> std::io::Result<Vec<u8>> {
    read_all(Lz4Reader::new(Cursor::new(bytes)))
}

/// A legacy LZ4 frame: the legacy magic, then one block with its length.
fn lz4_legacy_frame(block: &[u8]) -> Vec<u8> {
    let mut legacy = LZ4_LEGACY_MAGIC.to_le_bytes().to_vec();
    legacy.extend_from_slice(&(block.len() as u32).to_le_bytes());
    legacy.extend_from_slice(block);
    legacy
}

/// A skippable frame carrying `abc`, followed by two ordinary frames.
fn lz4_skippable_frame(first_frame: &[u8], second_frame: &[u8]) -> Vec<u8> {
    let mut skippable = LZ4_SKIPPABLE_MAGIC.to_le_bytes().to_vec();
    skippable.extend_from_slice(&3u32.to_le_bytes());
    skippable.extend_from_slice(b"abc");
    skippable.extend_from_slice(first_frame);
    skippable.extend_from_slice(second_frame);
    skippable
}

#[test]
fn lz4_frames_of_every_shape() {
    let (first, first_out) = Lz4Block::new().sequence(&[], b"hello ", 6, 18).finish(b"world");
    assert_eq!(first_out, b"hello hello hello hello world");
    // a block that copies from the one before it
    let (second, second_out) = Lz4Block::new().sequence(&first_out, b"!", 20, 12).finish(b" end");
    // literals and matches long enough to need the length extension bytes
    let long_literals = vec![b'x'; 300];
    let (long, long_out) = Lz4Block::new().sequence(&[], &long_literals, 1, 300).finish(b"tail");

    let independent = Lz4Options { independent: true, block_checksum: false, content_checksum: true, content_size: true };
    let dependent = Lz4Options { independent: false, block_checksum: true, content_checksum: true, content_size: false };
    let plain = Lz4Options { independent: true, block_checksum: false, content_checksum: false, content_size: false };

    let one = lz4_frame(&independent, &[(true, first.clone())], &first_out);
    let both_out: Vec<u8> = first_out.iter().chain(second_out.iter()).copied().collect();
    let two = lz4_frame(&dependent, &[(true, first.clone()), (true, second)], &both_out);
    let raw = lz4_frame(&plain, &[(false, b"raw bytes".to_vec())], b"raw bytes");
    let long_frame = lz4_frame(&independent, &[(true, long)], &long_out);

    let legacy = lz4_legacy_frame(&first);
    let skippable = lz4_skippable_frame(&one, &raw);
    let skippable_out: Vec<u8> = first_out.iter().chain(b"raw bytes".iter()).copied().collect();

    let shapes: Vec<(&str, Vec<u8>, Vec<u8>, bool)> = vec![
        ("independent block", one, first_out.clone(), true),
        ("dependent blocks with checksums", two, both_out, true),
        ("uncompressed block", raw, b"raw bytes".to_vec(), false),
        ("long literals and match", long_frame, long_out, true),
        ("legacy frame", legacy, first_out, false),
        ("skippable frame and two frames", skippable, skippable_out, false),
    ];
    for (label, stream, original, integrity) in &shapes {
        check_robust(&format!("lz4 {label}"), stream, original, &lz4_decode, *integrity);
    }
}

// ---- bzip2

const BZIP2_MULTI_BLOCK: &[u8] = include_bytes!("../../../tests/fixtures/bzip2/multi_block.bz2");
const BZIP2_MAGIC_IN_BLOCK: &[u8] = include_bytes!("../../../tests/fixtures/bzip2/magic_in_block.bz2");
const BZIP2_SMALL: &[u8] = include_bytes!("../../../tests/fixtures/bzip2/small.bz2");

fn bzip2_decode(bytes: Vec<u8>) -> std::io::Result<Vec<u8>> {
    read_all(Bzip2Reader::new(Box::new(Cursor::new(bytes))))
}

#[test]
fn a_bzip2_stream_of_several_blocks_is_read_to_its_end() {
    let mut expected = Vec::new();
    let mut row = 0usize;
    while expected.len() < 350_000 {
        expected.extend_from_slice(format!("{},name{},{}\n", row % 100, row % 97, row % 10).as_bytes());
        row += 1;
    }
    assert_eq!(bzip2_decode(BZIP2_MULTI_BLOCK.to_vec()).unwrap(), expected);
}

#[test]
fn a_block_magic_inside_a_bzip2_block_does_not_split_the_block() {
    // the symbol map of the block holds the bit pattern of the block magic: the scanner finds it at a bit offset that is
    // not a byte boundary, the two halves do not decode alone and are glued together again
    let symbols = [0x22u8, 0x23, 0x27, 0x29, 0x2f, 0x31, 0x33, 0x34, 0x37, 0x3a, 0x3d, 0x3e, 0x41, 0x43, 0x46, 0x47, 0x49, 0x4b, 0x4c, 0x4f];
    let expected: Vec<u8> = symbols.iter().copied().cycle().take(symbols.len() * 50).collect();
    assert_eq!(bzip2_decode(BZIP2_MAGIC_IN_BLOCK.to_vec()).unwrap(), expected);
    check_robust("bzip2 magic in block", BZIP2_MAGIC_IN_BLOCK, &expected, &bzip2_decode, true);
}

#[test]
fn a_small_bzip2_stream_survives_every_damage() {
    let expected = b"hello hello hello\nworld\n".repeat(3);
    check_robust("bzip2 small", BZIP2_SMALL, &expected, &bzip2_decode, true);
}
