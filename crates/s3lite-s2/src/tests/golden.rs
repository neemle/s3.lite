//! Golden tests for the compression codecs that reach disk or the wire (DOS-83): S2/Snappy streams and
//! blocks, the S2 index, zstd and gzip, against vectors written by the real Go libraries
//! (klauspost/compress v1.20.4, golang/snappy v1.0.0) with the options s3.lite uses.
//!
//! `tests/fixtures/go_s2/` holds the vectors the Go libraries wrote.
//!
//! The plain inputs are deterministic (splitmix64 + word list) and mirrored from the Go generator; the
//! manifest carries their SHA-256 so a generator drift fails loudly.
use std::io::Read;
use std::path::PathBuf;

use serde::Deserialize;
use sha2::{Digest, Sha256};

use super::Sink;
use crate as s2;
use s3lite_rt::block_on;

const WORDS: &str = "the of and to in is that it was for on are as with his they at be this from have or by one had not but what all were when we there can an your which their said if do will each about how up out them then she many some so these would other into has more her two like him see time could no make than first been its who now people my made over did down only way find use may water long little very after words called just where most know get through back much before go good new write our me man too any day same right look think also around another came come work three word must because does part even place well such here take why things help put years different away again off went old number great tell men say small every found still between name should home big give air line set own under read last never us left end along while might next sound below saw something thought both few those always looked show large often together asked house don't world going want school important until form food keep children feet land side without boy once animals life enough took sometimes four head above kind began almost live page got earth need far hand high year mother light country father let night picture being study second soon story since white ever paper hard near sentence better best across during today however sure knew it's try told young sun thing whole hear example heard several change answer room sea against top turned learn point city play toward five using himself usually";

struct Sm(u64);
impl Sm {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        mixed ^ (mixed >> 31)
    }
}

fn gen_random(n: usize, seed: u64) -> Vec<u8> {
    let mut random = Sm(seed);
    let mut bytes = Vec::with_capacity(n + 8);
    while bytes.len() < n {
        bytes.extend_from_slice(&random.next().to_le_bytes());
    }
    bytes.truncate(n);
    bytes
}

fn gen_text_v(n: usize, seed: u64, vocab: u64) -> Vec<u8> {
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

fn gen_repeat(n: usize, seed: u64, seg: usize) -> Vec<u8> {
    let segment = gen_random(seg, seed);
    let mut bytes = Vec::with_capacity(n + seg);
    while bytes.len() < n {
        bytes.extend_from_slice(&segment);
    }
    bytes.truncate(n);
    bytes
}

fn gen_mixed(n: usize, seed: u64) -> Vec<u8> {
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

#[derive(Debug, Clone, Deserialize)]
struct Plain {
    r#gen: String,
    size: usize,
    seed: u64,
    #[serde(default)]
    seg: usize,
}

impl Plain {
    fn bytes(&self) -> Vec<u8> {
        match self.r#gen.as_str() {
            "random" => gen_random(self.size, self.seed),
            "text" => gen_text_v(self.size, self.seed, 64),
            "repeat" => gen_repeat(self.size, self.seed, self.seg),
            "mixed" => gen_mixed(self.size, self.seed),
            other => panic!("unknown generator {other}"),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
struct Find {
    offset: i64,
    compressed: i64,
    uncompressed: i64,
}

#[derive(Debug, Clone, Deserialize)]
struct Case {
    name: String,
    kind: String,
    file: String,
    plain: Plain,
    sha256: String,
    opts: String,
    #[serde(default)]
    index_file: Option<String>,
    #[serde(default)]
    index_stripped_file: Option<String>,
    #[serde(default)]
    index_total_uncompressed: i64,
    #[serde(default)]
    index_total_compressed: i64,
    #[serde(default)]
    finds: Vec<Find>,
}

#[derive(Deserialize)]
struct Manifest {
    cases: Vec<Case>,
}

fn dir() -> PathBuf {
    // fixture shared with the root s3select_s2_input test
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("..").join("tests").join("fixtures").join("go_s2")
}

fn manifest() -> Manifest {
    let raw = std::fs::read(dir().join("manifest.json")).expect("tests/fixtures/go_s2/manifest.json (run scripts/gen_go_s2.sh gen)");
    serde_json::from_slice(&raw).expect("manifest.json")
}

fn read(name: &str) -> Vec<u8> {
    std::fs::read(dir().join(name)).unwrap_or_else(|error| panic!("read {name}: {error}"))
}

fn sha(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

// ---- helpers over the vendor::s2 API ----

/// Compress like s3.lite's newS2CompressReader: io.Copy in 32KiB writes, then CloseIndex.
fn rust_compress(plain: &[u8], options: Vec<s2::WriterOption>, chunk: usize) -> (Vec<u8>, Vec<u8>) {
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

fn decode_all(stream: &[u8]) -> Vec<u8> {
    let mut reader = s2::new_reader_sync(std::io::Cursor::new(stream.to_vec()));
    let mut out = Vec::new();
    reader.read_to_end(&mut out).expect("s2 stream decode");
    out
}

/// The s3.lite GET path for a range: index -> (compressedOffset, partSkip) -> reader on the tail of the
/// stream with ReaderIgnoreStreamIdentifier + Skip -> LimitReader.
fn range_read(stream: &[u8], stripped_index: &[u8], off: i64, n: usize) -> Vec<u8> {
    let mut idx = s2::Index::default();
    idx.load(&s2::restore_index_headers(stripped_index)).expect("index load");
    let (co, uo) = idx.find(off).expect("find");
    let mut reader = s2::new_reader(std::io::Cursor::new(stream[co as usize..].to_vec()), vec![s2::reader_ignore_stream_identifier()]);
    reader.skip(off - uo).expect("skip");
    let mut out = Vec::new();
    block_on(tokio::io::AsyncReadExt::read_to_end(&mut tokio::io::AsyncReadExt::take(reader, n as u64), &mut out)).expect("range read");
    out
}

fn offsets(total: usize) -> Vec<i64> {
    let end = total as i64;
    [0, 1, 1 << 20, (1 << 20) + 5, (2 << 20) + 511, end / 2, end - 1, end / 3 * 2].into_iter().filter(|offset| *offset >= 0 && *offset < end).collect()
}

// ---------------------------------------------------------------------------------------------
// Go -> Rust
// ---------------------------------------------------------------------------------------------

#[test]
fn plain_generators_match_go() {
    for case in manifest().cases {
        assert_eq!(sha(&case.plain.bytes()), case.sha256, "plain data for {} drifted from the Go generator", case.name);
    }
}

#[test]
fn go_streams_decode() {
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
fn go_empty_stream_is_empty() {
    // Go writes nothing for an empty stream; the reader must accept the 0-byte object.
    assert!(read("empty_ref.s2").is_empty());
    assert!(decode_all(&[]).is_empty());
}

#[test]
fn go_stream_headers() {
    // S2 identifier for s2 writers, sNaPpY for WriterSnappyCompat and golang/snappy.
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
fn go_indexes_load_find_and_range_read() {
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
fn go_trailing_index_stream() {
    // WriterAddIndex appends the index as the last chunk; readers skip it like any skippable chunk.
    let case = manifest().cases.into_iter().find(|case| case.name == "mixed1100k_addindex").unwrap();
    let stream = read(&case.file);
    assert_eq!(decode_all(&stream), case.plain.bytes(), "trailing index chunk must be skipped by readers");
}

#[test]
fn go_blocks_decode() {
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
fn go_zstd_and_gzip_decode() {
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

#[test]
fn s2_decoder_rejects_corruption() {
    let case = manifest().cases.into_iter().find(|case| case.name == "text100k_ref").unwrap();
    let good = read(&case.file);
    let plain = case.plain.bytes();
    // flipped payload byte => CRC / decode error, never silently wrong data
    let mut bad = good.clone();
    let at = bad.len() / 2;
    bad[at] ^= 0x55;
    let mut out = Vec::new();
    let res = s2::new_reader_sync(std::io::Cursor::new(bad)).read_to_end(&mut out);
    assert!(res.is_err() || out != plain, "corruption must be detected");
    assert!(res.is_err(), "CRC must catch a flipped byte");
    // truncated stream
    let res = s2::new_reader_sync(std::io::Cursor::new(good[..good.len() - 7].to_vec())).read_to_end(&mut Vec::new());
    assert!(res.is_err());
    // not an s2 stream at all
    assert!(s2::new_reader_sync(std::io::Cursor::new(b"hello world".to_vec())).read_to_end(&mut Vec::new()).is_err());
}

// ---------------------------------------------------------------------------------------------
// Rust -> Rust
// ---------------------------------------------------------------------------------------------

fn mixed(size: usize) -> Vec<u8> {
    Plain { r#gen: "mixed".into(), size, seed: 7, seg: 0 }.bytes()
}

type Variant = (&'static str, Vec<u8>, Vec<s2::WriterOption>);

fn variants() -> Vec<Variant> {
    vec![
        ("srv_text100k", gen_text_v(100_000, 5, 64), vec![s2::writer_better_compression()]),
        ("srv_mixed2200k", mixed(2_200_000), vec![s2::writer_better_compression()]),
        ("fast_mixed1200k", mixed(1_200_000), vec![]),
        ("pad256_mixed1100k", mixed(1_100_000), vec![s2::writer_padding(256), s2::writer_better_compression()]),
        ("pad256_tiny100", gen_text_v(100, 4, 64), vec![s2::writer_padding(256), s2::writer_better_compression()]),
        ("meta128k_mixed1m", mixed(1_000_000), vec![s2::writer_block_size(128 << 10), s2::writer_concurrency(2)]),
        ("blk4k_mixed200k", mixed(200_000), vec![s2::writer_block_size(4 << 10)]),
        ("repeat_long_offsets", gen_repeat(1_000_000, 8, 70_000), vec![s2::writer_better_compression()]),
        ("repeat_period1000_4mblock", gen_repeat(3_000_000, 9, 1000), vec![s2::writer_block_size(4 << 20), s2::writer_better_compression()]),
        ("random66k", gen_random(66_000, 6), vec![s2::writer_better_compression()]),
        ("tiny1", gen_random(1, 2), vec![s2::writer_better_compression()]),
        ("tiny31_32_33", gen_text_v(33, 3, 64), vec![s2::writer_better_compression()]),
    ]
}

#[test]
fn rust_streams_roundtrip_all_variants() {
    for (name, plain, options) in variants() {
        for chunk in [32 << 10, 1 << 20, 4 << 20, 777] {
            let (out, index) = rust_compress(&plain, options.clone(), chunk);
            assert_eq!(decode_all(&out), plain, "{name} chunk {chunk}");
            if !index.is_empty() {
                let stripped = s2::remove_index_headers(&index);
                assert!(!stripped.is_empty(), "{}", name);
                for off in offsets(plain.len()) {
                    let n = 20_000.min(plain.len() - off as usize);
                    assert!(range_read(&out, &stripped, off, n) == plain[off as usize..off as usize + n], "{name} chunk {chunk} range {off}");
                }
            }
        }
    }
}

#[test]
fn rust_writer_matches_go_semantics() {
    let plain = mixed(1_100_000);
    // padding: output is a multiple of 256, index says TotalCompressed = -1, padding is a skippable chunk
    let (out, idx) = rust_compress(&plain, vec![s2::writer_padding(256), s2::writer_better_compression()], 32 << 10);
    assert_eq!(out.len() % 256, 0);
    assert_eq!(decode_all(&out), plain);
    let mut ix = s2::Index::default();
    ix.load(&idx).unwrap();
    assert_eq!((ix.total_uncompressed, ix.total_compressed), (plain.len() as i64, -1));
    // CloseIndex does not put the index into the stream (s3.lite stores it in xl.meta)
    let (out, idx) = rust_compress(&plain, vec![s2::writer_better_compression()], 32 << 10);
    let mut ix = s2::Index::default();
    ix.load(&idx).unwrap();
    assert_eq!(ix.total_compressed, out.len() as i64);
    // block size bounds follow Go (>= 4KiB, <= 4MiB) and are reported on first use
    let mut w = s2::new_writer(Sink::default(), vec![s2::writer_block_size(1024)]);
    assert!(block_on(w.write_from(b"x")).is_err());
    // empty stream writes nothing, like Go
    let (out, _) = rust_compress(&[], vec![s2::writer_better_compression()], 1);
    assert!(out.is_empty());
}

#[test]
fn rust_blocks_roundtrip() {
    let inputs: Vec<Vec<u8>> = vec![
        vec![],
        b"x".to_vec(),
        gen_text_v(100, 4, 64),
        gen_text_v(100_000, 5, 64),
        gen_random(5000, 6),
        gen_repeat(1_000_000, 8, 70_000),
        gen_repeat(3_000_000, 9, 1000),
        gen_mixed(500_000, 10),
        vec![0u8; 5 << 20],
    ];
    for input in inputs {
        let encoded = s2::encode_value(&input);
        assert_eq!(s2::decode_value(&encoded).unwrap(), input, "Encode len {}", input.len());
    }
    // repeats and long offsets must actually be used (compression ratio proves it)
    let length = s2::encode_value(&gen_repeat(1_000_000, 8, 70_000)).len();
    assert!(length < 120_000, "long-offset repeat block is {length} bytes");
    assert!(s2::encode_value(&gen_repeat(3_000_000, 9, 1000)).len() < 3_000);
}

#[test]
fn queue_store_block_roundtrip_with_go_block() {
    // internal/store/queuestore.go: os.WriteFile(path, s2.Encode(nil, b)) / s2.Decode on load.
    let case = manifest().cases.into_iter().find(|case| case.name == "block_encode_text100").unwrap();
    assert_eq!(s2::decode_value(&read(&case.file)).unwrap(), case.plain.bytes());
}
