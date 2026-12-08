use crate as s2;
use std::io::Read;
use std::path::PathBuf;
use sha2::{Digest, Sha256};
use crate::tests::Sink;
use s3lite_rt::block_on;
use crate::tests::golden::constants::WORDS;
use crate::tests::golden::sm::Sm;
use crate::tests::golden::manifest::Manifest;

pub(super) fn gen_random(n: usize, seed: u64) -> Vec<u8> {
    let mut random = Sm(seed);
    let mut bytes = Vec::with_capacity(n + 8);
    while bytes.len() < n {
        bytes.extend_from_slice(&random.next().to_le_bytes());
    }
    bytes.truncate(n);
    bytes
}

pub(super) fn gen_text_v(n: usize, seed: u64, vocab: u64) -> Vec<u8> {
    let words: Vec<&str> = WORDS.split_whitespace().take(64).collect();
    let mut random = Sm(seed);
    let mut bytes = Vec::with_capacity(n + 16);
    while bytes.len() < n {
        bytes.extend_from_slice(words[(random.next() % vocab) as usize].as_bytes());
        if random.next().is_multiple_of(16) {
            bytes.extend_from_slice(b".\n");
        } else {
            bytes.push(b' ');
        }
    }
    bytes.truncate(n);
    bytes
}

pub(super) fn gen_repeat(n: usize, seed: u64, seg: usize) -> Vec<u8> {
    let segment = gen_random(seg, seed);
    let mut bytes = Vec::with_capacity(n + seg);
    while bytes.len() < n {
        bytes.extend_from_slice(&segment);
    }
    bytes.truncate(n);
    bytes
}

pub(super) fn gen_mixed(n: usize, seed: u64) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(n + 100_000);
    let mut i = 0u64;
    while bytes.len() < n {
        match i % 3 {
            0 => bytes.extend_from_slice(&gen_random(300, seed + i)),
            1 => bytes.extend_from_slice(&gen_text_v(6000, seed + i, 4)),
            _ => bytes.extend_from_slice(&gen_repeat(20000, seed + i, 777)),
        }
        i += 1;
    }
    bytes.truncate(n);
    bytes
}

fn dir() -> PathBuf {
    // fixture shared with the root s3select_s2_input test
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("..").join("tests").join("fixtures").join("reference_s2")
}

pub(super) fn manifest() -> Manifest {
    let raw = std::fs::read(dir().join("manifest.json")).expect("tests/fixtures/reference_s2/manifest.json (run scripts/gen_go_s2.sh gen)");
    serde_json::from_slice(&raw).expect("manifest.json")
}

pub(super) fn read(name: &str) -> Vec<u8> {
    std::fs::read(dir().join(name)).unwrap_or_else(|error| panic!("read {name}: {error}"))
}

fn sha(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

// ---- helpers over the vendor::s2 API ----

/// Compress like s3.lite's newS2CompressReader: io.Copy in 32KiB writes, then CloseIndex.
pub(super) fn rust_compress(plain: &[u8], options: Vec<s2::WriterOption>, chunk: usize) -> (Vec<u8>, Vec<u8>) {
    let sink = Sink::default();
    let mut w = s2::new_writer(sink.clone(), options);
    for piece in plain.chunks(chunk.max(1)) {
        block_on(w.write_from(piece)).expect("write");
    }
    let (index, result) = block_on(w.close_index());
    result.expect("close");
    let out = sink.bytes();
    (out, index)
}

pub(super) fn decode_all(stream: &[u8]) -> Vec<u8> {
    let mut reader = s2::new_reader_sync(std::io::Cursor::new(stream.to_vec()));
    let mut out = Vec::new();
    reader.read_to_end(&mut out).expect("s2 stream decode");
    out
}

/// The s3.lite GET path for a range: index -> (compressedOffset, partSkip) -> reader on the tail of the
/// stream with ReaderIgnoreStreamIdentifier + Skip -> LimitReader.
pub(super) fn range_read(stream: &[u8], stripped_index: &[u8], off: i64, n: usize) -> Vec<u8> {
    let mut idx = s2::Index::default();
    idx.load(&s2::restore_index_headers(stripped_index)).expect("index load");
    let (co, uo) = idx.find(off).expect("find");
    let mut reader = s2::new_reader(std::io::Cursor::new(stream[co as usize..].to_vec()), vec![s2::reader_ignore_stream_identifier()]);
    reader.skip(off - uo).expect("skip");
    let mut out = Vec::new();
    block_on(tokio::io::AsyncReadExt::read_to_end(&mut tokio::io::AsyncReadExt::take(reader, n as u64), &mut out)).expect("range read");
    out
}

pub(super) fn offsets(total: usize) -> Vec<i64> {
    let end = total as i64;
    [0, 1, 1 << 20, (1 << 20) + 5, (2 << 20) + 511, end / 2, end - 1, end / 3 * 2].into_iter().filter(|offset| *offset >= 0 && *offset < end).collect()
}

// ---------------------------------------------------------------------------------------------
// The reference -> Rust
// ---------------------------------------------------------------------------------------------

#[test]
fn plain_generators_match_the_reference() {
    for case in manifest().cases {
        assert_eq!(sha(&case.plain.bytes()), case.sha256, "plain data for {} drifted from the reference generator", case.name);
    }
}

#[test]
fn reference_streams_decode() {
    let fixtures = manifest();
    let mut n = 0;
    for case in fixtures.cases.iter().filter(|case| case.kind == "s2stream" || case.kind == "snappystream") {
        let stream = read(&case.file);
        let plain = case.plain.bytes();
        let got = decode_all(&stream);
        assert_eq!(got.len(), plain.len(), "{} ({}): length", case.name, case.opts);
        assert!(got == plain, "{} ({}): content", case.name, case.opts);

        // async reader with lazy Skip (GetObjectReader path)
        let skip = (plain.len() / 3) as i64;
        let mut ar = s2::new_reader(Box::new(std::io::Cursor::new(stream)), Vec::new());
        ar.skip(skip).unwrap();
        let mut rest = Vec::new();
        block_on(tokio::io::AsyncReadExt::read_to_end(&mut ar, &mut rest)).unwrap_or_else(|error| panic!("{}: async skip read: {:#}", case.name, error));
        assert!(rest == plain[skip as usize..], "{}: async reader after Skip({})", case.name, skip);
        n += 1;
    }
    assert!(n >= 25, "only {n} stream cases");
}

#[test]
fn reference_empty_stream_is_empty() {
    // The reference writes nothing for an empty stream; the reader must accept the 0-byte object.
    assert!(read("empty_ref.s2").is_empty());
    assert!(decode_all(&[]).is_empty());
}

#[test]
fn reference_stream_headers() {
    // S2 identifier for s2 writers, sNaPpY for WriterSnappyCompat and snappy.
    for case in manifest().cases {
        if case.kind != "s2stream" && case.kind != "snappystream" {
            continue;
        }
        let bytes = read(&case.file);
        if bytes.is_empty() {
            continue;
        }
        let want: &[u8] = if case.name.contains("snappycompat") || case.kind == "snappystream" { b"\xff\x06\x00\x00sNaPpY" } else { b"\xff\x06\x00\x00S2sTwO" };
        assert_eq!(&bytes[..10], want, "{}", case.name);
    }
}

#[test]
fn reference_indexes_load_find_and_range_read() {
    let fixtures = manifest();
    let mut n = 0;
    for case in fixtures.cases.iter().filter(|case| case.index_file.is_some()) {
        let stream = read(&case.file);
        let plain = case.plain.bytes();
        let full = read(case.index_file.as_ref().unwrap());
        let stripped = read(case.index_stripped_file.as_ref().unwrap());

        let mut idx = s2::Index::default();
        let rest = idx.load(&full).unwrap_or_else(|error| panic!("{}: Load: {:#}", case.name, error));
        assert!(rest.is_empty(), "{}", case.name);
        assert_eq!(idx.total_uncompressed, case.index_total_uncompressed, "{}", case.name);
        assert_eq!(idx.total_compressed, case.index_total_compressed, "{}: TotalCompressed (-1 when padded)", case.name);

        // what s3.lite stores in Parts[].Index and restores on read
        assert_eq!(s2::remove_index_headers(&full), stripped, "{}: RemoveIndexHeaders", case.name);
        assert_eq!(s2::restore_index_headers(&stripped), full, "{}: RestoreIndexHeaders", case.name);

        for f in &case.finds {
            let (co, uo) = idx.find(f.offset).unwrap();
            assert_eq!((co, uo), (f.compressed, f.uncompressed), "{}: Find({})", case.name, f.offset);
        }
        for off in offsets(plain.len()) {
            let n_ = 50_000.min(plain.len() - off as usize);
            let got = range_read(&stream, &stripped, off, n_);
            assert!(got == plain[off as usize..off as usize + n_], "{}: range at {}", case.name, off);
        }
        n += 1;
    }
    assert!(n >= 9, "only {n} indexed cases");
}

#[test]
fn reference_trailing_index_stream() {
    // WriterAddIndex appends the index as the last chunk; readers skip it like any skippable chunk.
    let case = manifest().cases.into_iter().find(|case| case.name == "mixed1100k_addindex").unwrap();
    let stream = read(&case.file);
    assert_eq!(decode_all(&stream), case.plain.bytes(), "trailing index chunk must be skipped by readers");
}

#[test]
fn reference_blocks_decode() {
    let mut n = 0;
    for case in manifest().cases.iter().filter(|case| case.kind == "s2block" || case.kind == "snappyblock") {
        let bytes = read(&case.file);
        let plain = case.plain.bytes();
        assert_eq!(crate::block::decoded_len(&bytes).unwrap().0, plain.len(), "{}", case.name);
        let got = s2::decode_value(&bytes).unwrap_or_else(|error| panic!("{} ({}): {:#}", case.name, case.opts, error));
        assert!(got == plain, "{} ({})", case.name, case.opts);
        n += 1;
    }
    assert!(n >= 20, "{}", n);
}

#[test]
fn reference_zstd_and_gzip_decode() {
    for case in manifest().cases.iter().filter(|case| case.kind == "zstd" || case.kind == "gzip") {
        let bytes = read(&case.file);
        let plain = case.plain.bytes();
        let mut got = Vec::new();
        if case.kind == "zstd" {
            // data-usage-cache reads with the streaming decoder
            let mut decoder = zstd::stream::read::Decoder::new(&bytes[..]).unwrap();
            decoder.read_to_end(&mut got).unwrap_or_else(|error| panic!("{}: {}", case.name, error));
            assert_eq!(zstd::stream::decode_all(&bytes[..]).unwrap(), plain, "{}: decode_all", case.name);
        } else {
            flate2::read::MultiGzDecoder::new(&bytes[..]).read_to_end(&mut got).unwrap_or_else(|error| panic!("{}: {}", case.name, error));
        }
        assert!(got == plain, "{} ({})", case.name, case.opts);
    }
}
