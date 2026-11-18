//! Golden tests for the compression codecs that reach disk or the wire (DOS-83): S2/Snappy streams and
//! blocks, the S2 index, zstd and gzip, against vectors written by the real Go libraries
//! (klauspost/compress v1.20.4, golang/snappy v1.0.0) with the options s3.lite uses.
//!
//! * `tests/fixtures/go_s2/` is produced by `scripts/gen_go_s2.sh gen` (Go program `scripts/go_s2/main.go`).
//! * The reverse direction: with `S3LITE_S2_RUST_OUT=<dir>` this test also writes what Rust encoders produce into
//!   `<dir>` (+ `rust_manifest.json`); `scripts/gen_go_s2.sh verify <dir>` then has Go decode all of it.
//!
//! The plain inputs are deterministic (splitmix64 + word list) and mirrored from the Go generator; the
//! manifest carries their SHA-256 so a generator drift fails loudly.
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use s3lite_s2 as s2;
use s3lite_rt::block_on;

const WORDS: &str = "the of and to in is that it was for on are as with his they at be this from have or by one had not but what all were when we there can an your which their said if do will each about how up out them then she many some so these would other into has more her two like him see time could no make than first been its who now people my made over did down only way find use may water long little very after words called just where most know get through back much before go good new write our me man too any day same right look think also around another came come work three word must because does part even place well such here take why things help put years different away again off went old number great tell men say small every found still between name should home big give air line set own under read last never us left end along while might next sound below saw something thought both few those always looked show large often together asked house don't world going want school important until form food keep children feet land side without boy once animals life enough took sometimes four head above kind began almost live page got earth need far hand high year mother light country father let night picture being study second soon story since white ever paper hard near sentence better best across during today however sure knew it's try told young sun thing whole hear example heard several change answer room sea against top turned learn point city play toward five using himself usually";

struct Sm(u64);
impl Sm {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
}

fn gen_random(n: usize, seed: u64) -> Vec<u8> {
    let mut r = Sm(seed);
    let mut b = Vec::with_capacity(n + 8);
    while b.len() < n {
        b.extend_from_slice(&r.next().to_le_bytes());
    }
    b.truncate(n);
    b
}

fn gen_text_v(n: usize, seed: u64, vocab: u64) -> Vec<u8> {
    let words: Vec<&str> = WORDS.split_whitespace().take(64).collect();
    let mut r = Sm(seed);
    let mut b = Vec::with_capacity(n + 16);
    while b.len() < n {
        b.extend_from_slice(words[(r.next() % vocab) as usize].as_bytes());
        if r.next().is_multiple_of(16) {
            b.extend_from_slice(b".\n");
        } else {
            b.push(b' ');
        }
    }
    b.truncate(n);
    b
}

fn gen_repeat(n: usize, seed: u64, seg: usize) -> Vec<u8> {
    let s = gen_random(seg, seed);
    let mut b = Vec::with_capacity(n + seg);
    while b.len() < n {
        b.extend_from_slice(&s);
    }
    b.truncate(n);
    b
}

fn gen_mixed(n: usize, seed: u64) -> Vec<u8> {
    let mut b = Vec::with_capacity(n + 100_000);
    let mut i = 0u64;
    while b.len() < n {
        match i % 3 {
            0 => b.extend_from_slice(&gen_random(300, seed + i)),
            1 => b.extend_from_slice(&gen_text_v(6000, seed + i, 4)),
            _ => b.extend_from_slice(&gen_repeat(20000, seed + i, 777)),
        }
        i += 1;
    }
    b.truncate(n);
    b
}

#[derive(Debug, Clone, Deserialize, Serialize)]
struct Plain {
    r#gen: String,
    size: usize,
    seed: u64,
    #[serde(default, skip_serializing_if = "is_zero")]
    seg: usize,
}

fn is_zero(v: &usize) -> bool {
    *v == 0
}

impl Plain {
    fn bytes(&self) -> Vec<u8> {
        match self.r#gen.as_str() {
            "random" => gen_random(self.size, self.seed),
            "text" => gen_text_v(self.size, self.seed, 64),
            "repeat" => gen_repeat(self.size, self.seed, self.seg),
            "mixed" => gen_mixed(self.size, self.seed),
            g => panic!("unknown generator {g}"),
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
    std::fs::read(dir().join(name)).unwrap_or_else(|e| panic!("read {name}: {e}"))
}

fn sha(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

// ---- helpers over the vendor::s2 API ----

#[derive(Clone, Default)]
struct Sink(Arc<Mutex<Vec<u8>>>);

impl tokio::io::AsyncWrite for Sink {
    fn poll_write(self: std::pin::Pin<&mut Self>, _cx: &mut std::task::Context<'_>, p: &[u8]) -> std::task::Poll<std::io::Result<usize>> {
        self.0.lock().unwrap().extend_from_slice(p);
        std::task::Poll::Ready(Ok(p.len()))
    }
    fn poll_flush(self: std::pin::Pin<&mut Self>, _cx: &mut std::task::Context<'_>) -> std::task::Poll<std::io::Result<()>> {
        std::task::Poll::Ready(Ok(()))
    }
    fn poll_shutdown(self: std::pin::Pin<&mut Self>, _cx: &mut std::task::Context<'_>) -> std::task::Poll<std::io::Result<()>> {
        std::task::Poll::Ready(Ok(()))
    }
}

/// Compress like s3.lite's newS2CompressReader: io.Copy in 32KiB writes, then CloseIndex.
fn rust_compress(plain: &[u8], options: Vec<s2::WriterOption>, chunk: usize) -> (Vec<u8>, Vec<u8>) {
    let sink = Sink::default();
    let mut w = s2::new_writer(sink.clone(), options);
    for c in plain.chunks(chunk.max(1)) {
        block_on(w.write_from(c)).expect("write");
    }
    let (index, r) = block_on(w.close_index());
    r.expect("close");
    let out = sink.0.lock().unwrap().clone();
    (out, index)
}

fn decode_all(stream: &[u8]) -> Vec<u8> {
    let mut r = s2::new_reader_sync(std::io::Cursor::new(stream.to_vec()));
    let mut out = Vec::new();
    r.read_to_end(&mut out).expect("s2 stream decode");
    out
}

/// The s3.lite GET path for a range: index -> (compressedOffset, partSkip) -> reader on the tail of the
/// stream with ReaderIgnoreStreamIdentifier + Skip -> LimitReader.
fn range_read(stream: &[u8], stripped_index: &[u8], off: i64, n: usize) -> Vec<u8> {
    let mut idx = s2::Index::default();
    idx.load(&s2::restore_index_headers(stripped_index)).expect("index load");
    let (co, uo) = idx.find(off).expect("find");
    let mut r = s2::new_reader_sync_opts(std::io::Cursor::new(stream[co as usize..].to_vec()), vec![s2::reader_ignore_stream_identifier()]);
    r.skip(off - uo).expect("skip");
    let mut out = Vec::new();
    r.take(n as u64).read_to_end(&mut out).expect("range read");
    out
}

fn offsets(total: usize) -> Vec<i64> {
    let t = total as i64;
    [0, 1, 1 << 20, (1 << 20) + 5, (2 << 20) + 511, t / 2, t - 1, t / 3 * 2].into_iter().filter(|o| *o >= 0 && *o < t).collect()
}

// ---------------------------------------------------------------------------------------------
// Go -> Rust
// ---------------------------------------------------------------------------------------------

#[test]
fn plain_generators_match_go() {
    for c in manifest().cases {
        assert_eq!(sha(&c.plain.bytes()), c.sha256, "plain data for {} drifted from the Go generator", c.name);
    }
}

#[test]
fn go_streams_decode() {
    let m = manifest();
    let mut n = 0;
    for c in m.cases.iter().filter(|c| c.kind == "s2stream" || c.kind == "snappystream") {
        let stream = read(&c.file);
        let plain = c.plain.bytes();
        let got = decode_all(&stream);
        assert_eq!(got.len(), plain.len(), "{} ({}): length", c.name, c.opts);
        assert!(got == plain, "{} ({}): content", c.name, c.opts);

        // async reader with lazy Skip (GetObjectReader path)
        let skip = (plain.len() / 3) as i64;
        let mut ar = s2::new_reader(Box::new(std::io::Cursor::new(stream)), Vec::new());
        ar.skip(skip).unwrap();
        let mut rest = Vec::new();
        block_on(tokio::io::AsyncReadExt::read_to_end(&mut ar, &mut rest)).unwrap_or_else(|e| panic!("{}: async skip read: {:#}", c.name, e));
        assert!(rest == plain[skip as usize..], "{}: async reader after Skip({})", c.name, skip);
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
    for c in manifest().cases {
        if c.kind != "s2stream" && c.kind != "snappystream" {
            continue;
        }
        let b = read(&c.file);
        if b.is_empty() {
            continue;
        }
        let want: &[u8] = if c.name.contains("snappycompat") || c.kind == "snappystream" { b"\xff\x06\x00\x00sNaPpY" } else { b"\xff\x06\x00\x00S2sTwO" };
        assert_eq!(&b[..10], want, "{}", c.name);
    }
}

#[test]
fn go_indexes_load_find_and_range_read() {
    let m = manifest();
    let mut n = 0;
    for c in m.cases.iter().filter(|c| c.index_file.is_some()) {
        let stream = read(&c.file);
        let plain = c.plain.bytes();
        let full = read(c.index_file.as_ref().unwrap());
        let stripped = read(c.index_stripped_file.as_ref().unwrap());

        let mut idx = s2::Index::default();
        let rest = idx.load(&full).unwrap_or_else(|e| panic!("{}: Load: {:#}", c.name, e));
        assert!(rest.is_empty(), "{}", c.name);
        assert_eq!(idx.total_uncompressed, c.index_total_uncompressed, "{}", c.name);
        assert_eq!(idx.total_compressed, c.index_total_compressed, "{}: TotalCompressed (-1 when padded)", c.name);

        // what s3.lite stores in Parts[].Index and restores on read
        assert_eq!(s2::remove_index_headers(&full), stripped, "{}: RemoveIndexHeaders", c.name);
        assert_eq!(s2::restore_index_headers(&stripped), full, "{}: RestoreIndexHeaders", c.name);

        for f in &c.finds {
            let (co, uo) = idx.find(f.offset).unwrap();
            assert_eq!((co, uo), (f.compressed, f.uncompressed), "{}: Find({})", c.name, f.offset);
        }
        for off in offsets(plain.len()) {
            let n_ = 50_000.min(plain.len() - off as usize);
            let got = range_read(&stream, &stripped, off, n_);
            assert!(got == plain[off as usize..off as usize + n_], "{}: range at {}", c.name, off);
        }
        n += 1;
    }
    assert!(n >= 9, "only {n} indexed cases");
}

#[test]
fn go_trailing_index_stream() {
    // WriterAddIndex appends the index as the last chunk; LoadStream finds it at the end.
    let c = manifest().cases.into_iter().find(|c| c.name == "mixed1100k_addindex").unwrap();
    let stream = read(&c.file);
    let mut idx = s2::Index::default();
    idx.load_stream(&stream).expect("LoadStream");
    assert_eq!(idx.total_uncompressed, c.plain.size as i64);
    assert_eq!(decode_all(&stream), c.plain.bytes(), "trailing index chunk must be skipped by readers");
}

#[test]
fn go_blocks_decode() {
    let mut n = 0;
    for c in manifest().cases.iter().filter(|c| c.kind == "s2block" || c.kind == "snappyblock") {
        let b = read(&c.file);
        let plain = c.plain.bytes();
        assert_eq!(s2::decoded_len(&b).unwrap(), plain.len(), "{}", c.name);
        let got = s2::decode_value(&b).unwrap_or_else(|e| panic!("{} ({}): {:#}", c.name, c.opts, e));
        assert!(got == plain, "{} ({})", c.name, c.opts);
        n += 1;
    }
    assert!(n >= 20, "{}", n);
}

#[test]
fn go_zstd_and_gzip_decode() {
    for c in manifest().cases.iter().filter(|c| c.kind == "zstd" || c.kind == "gzip") {
        let b = read(&c.file);
        let plain = c.plain.bytes();
        let mut got = Vec::new();
        if c.kind == "zstd" {
            // data-usage-cache reads with the streaming decoder
            let mut d = zstd::stream::read::Decoder::new(&b[..]).unwrap();
            d.read_to_end(&mut got).unwrap_or_else(|e| panic!("{}: {}", c.name, e));
            assert_eq!(zstd::stream::decode_all(&b[..]).unwrap(), plain, "{}: decode_all", c.name);
        } else {
            flate2::read::MultiGzDecoder::new(&b[..]).read_to_end(&mut got).unwrap_or_else(|e| panic!("{}: {}", c.name, e));
        }
        assert!(got == plain, "{} ({})", c.name, c.opts);
    }
}

#[test]
fn s2_decoder_rejects_corruption() {
    let c = manifest().cases.into_iter().find(|c| c.name == "text100k_ref").unwrap();
    let good = read(&c.file);
    let plain = c.plain.bytes();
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
// Rust -> Rust and byte-identical framing against Go
// ---------------------------------------------------------------------------------------------

#[test]
fn uncompressed_writer_is_byte_identical_to_go() {
    // WriterUncompressed has no heuristics: framing, CRCs and the index must equal Go's bytes exactly.
    let c = manifest().cases.into_iter().find(|c| c.name == "mixed40k_uncompressed").unwrap();
    let plain = c.plain.bytes();
    let (out, index) = rust_compress(&plain, vec![s2::writer_uncompressed()], 32 << 10);
    assert_eq!(out, read(&c.file), "stream bytes");
    assert_eq!(index, read(c.index_file.as_ref().unwrap()), "index bytes");
}

#[test]
fn rust_streams_roundtrip_all_variants() {
    for (name, plain, options, snappy) in variants() {
        for chunk in [32 << 10, 1 << 20, 4 << 20, 777] {
            let (out, index) = rust_compress(&plain, options(), chunk);
            assert_eq!(decode_all(&out), plain, "{name} chunk {chunk}");
            if snappy && !out.is_empty() {
                assert_eq!(&out[..10], b"\xff\x06\x00\x00sNaPpY");
            }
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
    let plain = Plain { r#gen: "mixed".into(), size: 1_100_000, seed: 7, seg: 0 }.bytes();
    // padding: output is a multiple of 256, index says TotalCompressed = -1, padding is a skippable chunk
    let (out, idx) = rust_compress(&plain, vec![s2::writer_padding(256), s2::writer_better_compression()], 32 << 10);
    assert_eq!(out.len() % 256, 0);
    assert_eq!(decode_all(&out), plain);
    let mut ix = s2::Index::default();
    ix.load(&idx).unwrap();
    assert_eq!((ix.total_uncompressed, ix.total_compressed), (plain.len() as i64, -1));
    // CloseIndex without WriterAddIndex does not put the index into the stream (s3.lite stores it in xl.meta)
    let (out, idx) = rust_compress(&plain, vec![s2::writer_better_compression()], 32 << 10);
    let mut ix = s2::Index::default();
    ix.load(&idx).unwrap();
    assert_eq!(ix.total_compressed, out.len() as i64);
    assert!(ix.load_stream(&out).is_err(), "no trailing index expected");
    // WriterAddIndex does
    let (out2, _) = rust_compress(&plain, vec![s2::writer_better_compression(), s2::writer_add_index()], 32 << 10);
    let mut ix2 = s2::Index::default();
    ix2.load_stream(&out2).unwrap();
    assert_eq!(ix2.total_uncompressed, plain.len() as i64);
    // block size bounds follow Go (>= 4KiB, <= 4MiB, snappy <= 64KiB) and are reported on first use
    let mut w = s2::new_writer(Sink::default(), vec![s2::writer_block_size(1024)]);
    assert!(block_on(w.write_from(b"x")).is_err());
    let mut w = s2::new_writer(Sink::default(), vec![s2::writer_snappy_compat(), s2::writer_block_size(1 << 20)]);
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
    for p in inputs {
        let e = s2::encode_value(&p);
        assert_eq!(s2::decode_value(&e).unwrap(), p, "Encode len {}", p.len());
        assert!(e.len() as i64 <= s2::max_encoded_len(p.len()));
        if p.len() <= 1 << 16 {
            assert_eq!(s2::decode_value(&s2::encode_snappy(&p)).unwrap(), p);
        }
    }
    // repeats and long offsets must actually be used (compression ratio proves it)
    let l = s2::encode_value(&gen_repeat(1_000_000, 8, 70_000)).len();
    assert!(l < 120_000, "long-offset repeat block is {l} bytes");
    assert!(s2::encode_value(&gen_repeat(3_000_000, 9, 1000)).len() < 3_000);
}

#[test]
fn queue_store_block_roundtrip_with_go_block() {
    // internal/store/queuestore.go: os.WriteFile(path, s2.Encode(nil, b)) / s2.Decode on load.
    let c = manifest().cases.into_iter().find(|c| c.name == "block_encode_text100").unwrap();
    assert_eq!(s2::decode_value(&read(&c.file)).unwrap(), c.plain.bytes());
}

// ---------------------------------------------------------------------------------------------
// Rust -> Go (written to S3LITE_S2_RUST_OUT, verified by `scripts/gen_go_s2.sh verify`)
// ---------------------------------------------------------------------------------------------

type OptsFn = Box<dyn Fn() -> Vec<s2::WriterOption>>;

fn variants() -> Vec<(String, Vec<u8>, OptsFn, bool)> {
    let mixed = |n| Plain { r#gen: "mixed".into(), size: n, seed: 7, seg: 0 }.bytes();
    let mut v: Vec<(String, Vec<u8>, OptsFn, bool)> = Vec::new();
    let s3c: OptsFn = Box::new(|| vec![s2::writer_better_compression()]);
    v.push(("srv_text100k".into(), gen_text_v(100_000, 5, 64), s3c, false));
    v.push(("srv_mixed2200k".into(), mixed(2_200_000), Box::new(|| vec![s2::writer_better_compression()]), false));
    v.push(("fast_mixed1200k".into(), mixed(1_200_000), Box::new(Vec::new), false));
    v.push(("best_mixed900k".into(), mixed(900_000), Box::new(|| vec![s2::writer_best_compression()]), false));
    v.push(("snappycompat_mixed900k".into(), mixed(900_000), Box::new(|| vec![s2::writer_snappy_compat()]), true));
    v.push(("pad256_mixed1100k".into(), mixed(1_100_000), Box::new(|| vec![s2::writer_padding(256), s2::writer_better_compression()]), false));
    v.push(("pad256_tiny100".into(), gen_text_v(100, 4, 64), Box::new(|| vec![s2::writer_padding(256), s2::writer_better_compression()]), false));
    v.push(("uncompressed_mixed300k".into(), mixed(300_000), Box::new(|| vec![s2::writer_uncompressed()]), false));
    v.push(("meta128k_mixed1m".into(), mixed(1_000_000), Box::new(|| vec![s2::writer_block_size(128 << 10), s2::writer_concurrency(2)]), false));
    v.push(("addindex_mixed1100k".into(), mixed(1_100_000), Box::new(|| vec![s2::writer_add_index(), s2::writer_better_compression()]), false));
    v.push(("blk4k_mixed200k".into(), mixed(200_000), Box::new(|| vec![s2::writer_block_size(4 << 10)]), false));
    v.push(("repeat_long_offsets".into(), gen_repeat(1_000_000, 8, 70_000), Box::new(|| vec![s2::writer_better_compression()]), false));
    v.push(("repeat_period1000_4mblock".into(), gen_repeat(3_000_000, 9, 1000), Box::new(|| vec![s2::writer_block_size(4 << 20), s2::writer_better_compression()]), false));
    v.push(("random66k".into(), gen_random(66_000, 6), Box::new(|| vec![s2::writer_better_compression()]), false));
    v.push(("tiny1".into(), gen_random(1, 2), Box::new(|| vec![s2::writer_better_compression()]), false));
    v.push(("tiny31_32_33".into(), gen_text_v(33, 3, 64), Box::new(|| vec![s2::writer_better_compression()]), false));
    v.push(("flushonwrite_text100k".into(), gen_text_v(100_000, 5, 64), Box::new(|| vec![s2::writer_flush_on_write()]), false));
    v
}

#[derive(Serialize)]
struct RustCase {
    name: String,
    kind: String,
    file: String,
    plain: Plain,
    opts: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    index_file: Option<String>,
}

#[test]
fn rust_outputs_for_go_verification() {
    let out_dir = match std::env::var("S3LITE_S2_RUST_OUT") {
        Ok(d) if !d.is_empty() => PathBuf::from(d),
        _ => return, // only when producing the reverse-direction corpus
    };
    std::fs::create_dir_all(&out_dir).unwrap();
    let mut cases: Vec<RustCase> = Vec::new();
    let write = |name: &str, b: &[u8]| std::fs::write(out_dir.join(name), b).unwrap();

    // plain specs by variant name (mirror of variants())
    let spec = |name: &str| -> Plain {
        let m = |n: usize| Plain { r#gen: "mixed".into(), size: n, seed: 7, seg: 0 };
        match name {
            "srv_text100k" | "flushonwrite_text100k" => Plain { r#gen: "text".into(), size: 100_000, seed: 5, seg: 0 },
            "srv_mixed2200k" => m(2_200_000),
            "fast_mixed1200k" => m(1_200_000),
            "best_mixed900k" | "snappycompat_mixed900k" => m(900_000),
            "pad256_mixed1100k" | "addindex_mixed1100k" => m(1_100_000),
            "pad256_tiny100" => Plain { r#gen: "text".into(), size: 100, seed: 4, seg: 0 },
            "uncompressed_mixed300k" => m(300_000),
            "meta128k_mixed1m" => m(1_000_000),
            "blk4k_mixed200k" => m(200_000),
            "repeat_long_offsets" => Plain { r#gen: "repeat".into(), size: 1_000_000, seed: 8, seg: 70_000 },
            "repeat_period1000_4mblock" => Plain { r#gen: "repeat".into(), size: 3_000_000, seed: 9, seg: 1000 },
            "random66k" => Plain { r#gen: "random".into(), size: 66_000, seed: 6, seg: 0 },
            "tiny1" => Plain { r#gen: "random".into(), size: 1, seed: 2, seg: 0 },
            "tiny31_32_33" => Plain { r#gen: "text".into(), size: 33, seed: 3, seg: 0 },
            n => panic!("no spec for {n}"),
        }
    };
    for (name, plain, options, snappy) in variants() {
        let p = spec(&name);
        assert_eq!(p.bytes(), plain, "{name}");
        for chunk in [32usize << 10, 8 << 20] {
            let (out, index) = rust_compress(&plain, options(), chunk);
            let cname = format!("rust_{}_w{}", name, chunk >> 10);
            let file = format!("{cname}.s2");
            write(&file, &out);
            let mut index_file = None;
            if !index.is_empty() && index.len() > 4 {
                let f = format!("{cname}.idx");
                write(&f, &index);
                index_file = Some(f);
            }
            cases.push(RustCase { name: cname, kind: "s2stream".into(), file, plain: p.clone(), opts: format!("rust {} (write size {}KiB){}", name, chunk >> 10, if snappy { " snappy" } else { "" }), index_file });
        }
    }
    // blocks
    for (i, p) in [
        Plain { r#gen: "text".into(), size: 0, seed: 1, seg: 0 },
        Plain { r#gen: "text".into(), size: 100, seed: 16, seg: 0 },
        Plain { r#gen: "random".into(), size: 5000, seed: 17, seg: 0 },
        Plain { r#gen: "text".into(), size: 100_000, seed: 18, seg: 0 },
        Plain { r#gen: "repeat".into(), size: 1_000_000, seed: 19, seg: 70_000 },
        Plain { r#gen: "repeat".into(), size: 3_000_000, seed: 19, seg: 1000 },
        Plain { r#gen: "mixed".into(), size: 200_000, seed: 20, seg: 0 },
    ]
    .iter()
    .enumerate()
    {
        let b = p.bytes();
        let name = format!("rust_block_{i}");
        write(&format!("{name}.s2b"), &s2::encode_value(&b));
        cases.push(RustCase { name: name.clone(), kind: "s2block".into(), file: format!("{name}.s2b"), plain: p.clone(), opts: "rust s2::Encode".into(), index_file: None });
        if b.len() <= 1 << 16 {
            let name = format!("rust_snappyblock_{i}");
            write(&format!("{name}.szb"), &s2::encode_snappy(&b));
            cases.push(RustCase { name: name.clone(), kind: "snappyblock".into(), file: format!("{name}.szb"), plain: p.clone(), opts: "rust s2::EncodeSnappy".into(), index_file: None });
        }
    }
    // zstd as written by the data usage cache (level 1) and the update path (level 0 = default), gzip
    for (i, (p, level)) in [(Plain { r#gen: "mixed".into(), size: 300_000, seed: 21, seg: 0 }, 1), (Plain { r#gen: "text".into(), size: 100_000, seed: 22, seg: 0 }, 0), (Plain { r#gen: "text".into(), size: 0, seed: 24, seg: 0 }, 1)].iter().enumerate() {
        let name = format!("rust_zstd_{i}");
        let mut enc = zstd::stream::write::Encoder::new(Vec::new(), *level).unwrap();
        std::io::Write::write_all(&mut enc, &p.bytes()).unwrap();
        write(&format!("{name}.zst"), &enc.finish().unwrap());
        cases.push(RustCase { name: name.clone(), kind: "zstd".into(), file: format!("{name}.zst"), plain: p.clone(), opts: format!("rust zstd level {level}"), index_file: None });
    }
    {
        let p = Plain { r#gen: "text".into(), size: 100_000, seed: 25, seg: 0 };
        let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        std::io::Write::write_all(&mut enc, &p.bytes()).unwrap();
        write("rust_gzip.gz", &enc.finish().unwrap());
        cases.push(RustCase { name: "rust_gzip".into(), kind: "gzip".into(), file: "rust_gzip.gz".into(), plain: p, opts: "rust flate2 default".into(), index_file: None });
    }
    #[derive(Serialize)]
    struct Out {
        cases: Vec<RustCase>,
    }
    write("rust_manifest.json", &serde_json::to_vec_pretty(&Out { cases }).unwrap());
    let _ = Path::new(&out_dir);
}
