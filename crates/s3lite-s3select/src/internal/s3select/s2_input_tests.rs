//! S3 Select S2 / SNAPPY compressed input (DOS-83): `newProgressReader` with CompressionType S2 and SNAPPY
//! must decode what the real Go libraries wrote (klauspost/compress s2, golang/snappy), as Go's
//! `s2.NewReader` does. Vectors: `tests/fixtures/reference_s2/` (`scripts/gen_go_s2.sh gen`). The plain data is
//! checked through the SHA-256 the manifest carries (the generator is mirrored in `tests/golden_s2.rs`).
use std::io::{Cursor, Read};
use std::path::PathBuf;

use serde_json::Value;
use sha2::{Digest, Sha256};
use s3lite_kernel::internal::ioutil::IoCloser;
use super::{new_progress_reader, CompressionType, ProgressReaderHandle};

struct Mem(Cursor<Vec<u8>>);

impl Read for Mem {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        self.0.read(buffer)
    }
}

impl IoCloser for Mem {
    fn close(&mut self) -> anyhow::Result<()> {
        Ok(())
    }
}

fn dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("..").join("tests").join("fixtures").join("reference_s2")
}

fn manifest() -> Vec<Value> {
    let parsed: Value = serde_json::from_slice(&std::fs::read(dir().join("manifest.json")).unwrap()).unwrap();
    parsed["cases"].as_array().unwrap().clone()
}

fn sha(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|x| format!("{x:02x}")).collect()
}

/// Decodes `file` through the S3 Select progress reader; returns (plain, scanned bytes, processed bytes).
fn decode(file: &str, compression: CompressionType) -> std::io::Result<(Vec<u8>, i64, i64)> {
    let raw = std::fs::read(dir().join(file)).unwrap();
    let raw_len = raw.len() as i64;
    let pr = new_progress_reader(Box::new(Mem(Cursor::new(raw))), compression).expect("newProgressReader");
    let mut out = Vec::new();
    ProgressReaderHandle(pr.clone()).read_to_end(&mut out)?;
    let (scanned, processed) = pr.stats();
    assert_eq!(scanned, raw_len, "{file}: every compressed byte is accounted as scanned");
    Ok((out, scanned, processed))
}

#[test]
fn s2_type_reads_reference_s2_streams() {
    let mut n = 0;
    for case in manifest().iter().filter(|case| case["kind"] == "s2stream") {
        let (name, file) = (case["name"].as_str().unwrap(), case["file"].as_str().unwrap());
        let (plain, _, processed) = decode(file, CompressionType::S2).unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_eq!(sha(&plain), case["sha256"].as_str().unwrap(), "{name}");
        assert_eq!(processed, plain.len() as i64, "{name}: processed counts decompressed bytes");
        n += 1;
    }
    assert!(n >= 20, "expected the Go S2 stream vectors, got {n}");
}

#[test]
fn s2_type_reads_reference_snappy_streams() {
    // Go's s2.NewReader decodes the snappy framing too.
    for case in manifest().iter().filter(|case| case["kind"] == "snappystream") {
        let name = case["name"].as_str().unwrap();
        let (plain, _, _) = decode(case["file"].as_str().unwrap(), CompressionType::S2).unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_eq!(sha(&plain), case["sha256"].as_str().unwrap(), "{name}");
    }
}

#[test]
fn snappy_type_reads_reference_snappy_streams() {
    let mut n = 0;
    for case in manifest().iter().filter(|case| case["kind"] == "snappystream") {
        let name = case["name"].as_str().unwrap();
        let (plain, _, _) = decode(case["file"].as_str().unwrap(), CompressionType::Snappy).unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_eq!(sha(&plain), case["sha256"].as_str().unwrap(), "{name}");
        n += 1;
    }
    assert!(n >= 3, "expected the Go snappy stream vectors, got {n}");
}

#[test]
fn snappy_type_reads_s2_snappycompat_streams_within_64k_blocks() {
    // WriterSnappyCompat output is a snappy stream; blocks are <= 64KiB for the small inputs.
    let case = manifest().into_iter().find(|case| case["name"] == "text100k_snappycompat").expect("text100k_snappycompat");
    let (plain, _, _) = decode(case["file"].as_str().unwrap(), CompressionType::Snappy).unwrap();
    assert_eq!(sha(&plain), case["sha256"].as_str().unwrap());
}

#[test]
fn s2_type_rejects_corrupt_stream() {
    // flipped payload byte: the chunk CRC must fail, as in Go (and the error surfaces from read, not a panic)
    let case = manifest().into_iter().find(|case| case["name"] == "text100k_ref").expect("text100k_ref");
    let mut raw = std::fs::read(dir().join(case["file"].as_str().unwrap())).unwrap();
    let at = raw.len() / 2;
    raw[at] ^= 0xff;
    let pr = new_progress_reader(Box::new(Mem(Cursor::new(raw))), CompressionType::S2).unwrap();
    let mut out = Vec::new();
    assert!(ProgressReaderHandle(pr).read_to_end(&mut out).is_err());
}
