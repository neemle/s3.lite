//! The decompressors of S3 Select against the real Go ones (DOS-83): every compressed object of the end to end fixture
//! (gzip with flate errors of every kind, bzip2 blocks, lz4 frames with checksums, zstd frames cut or with a bad checksum) and
//! damaged copies of some of them (fuzz.json) is read
//! to its end with 4 KiB reads, here and by the Go libraries (tests/fixtures/go_s3select_codecs/gen/main.go): the number of
//! bytes, their crc32, the number of bytes taken from the source and the text of the error must be the same.
use base64::Engine;
use serde_json::Value;
use s3lite_s3select::internal::s3select::{gzipNewReader, Bzip2Reader, CompErr, Lz4Reader, ZstdReader};
use std::io::Read;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

const FIXTURE: &str = include_str!("../fixtures/go_s3select_e2e/cases.json");
const ANSWERS: &str = include_str!("../fixtures/go_s3select_codecs/answers.tsv");
const FUZZ: &str = include_str!("../fixtures/go_s3select_codecs/fuzz.json");
const GAPS: &str = include_str!("../fixtures/go_s3select_codecs/zstd_text_gaps.txt");

struct Counter<R> {
    r: R,
    n: Arc<AtomicUsize>,
}

impl<R: Read> Read for Counter<R> {
    fn read(&mut self, p: &mut [u8]) -> std::io::Result<usize> {
        let k = self.r.read(p)?;
        self.n.fetch_add(k, Ordering::SeqCst);
        Ok(k)
    }
}

fn codec(k: &str) -> &'static str {
    if k.starts_with("g_") || k.starts_with("fl_") {
        "gz"
    } else if k.starts_with("b_") {
        "bz2"
    } else if k.starts_with('z') && !k.starts_with("zd_") {
        "zst"
    } else if k.starts_with('l') {
        "lz4"
    } else {
        ""
    }
}

fn drain(r: &mut dyn Read) -> (usize, u32, String) {
    let mut buf = vec![0u8; 4096];
    let mut crc = flate2::Crc::new();
    let mut total = 0;
    loop {
        match r.read(&mut buf) {
            Ok(0) => return (total, crc.sum(), "EOF".to_string()),
            Ok(n) => {
                crc.update(&buf[..n]);
                total += n;
            }
            Err(e) => return (total, crc.sum(), CompErr::from_io(&e).map(std::string::ToString::to_string).unwrap_or_else(|| e.to_string())),
        }
    }
}

fn answer(c: &str, data: Vec<u8>) -> String {
    let n = Arc::new(AtomicUsize::new(0));
    let src = Counter { r: std::io::Cursor::new(data), n: n.clone() };
    let (total, sum, errs) = match c {
        "gz" => match gzipNewReader(Box::new(src)) {
            Err(e) => (0, 0, format!("NEW:{}", e)),
            Ok(mut z) => drain(&mut z),
        },
        "lz4" => drain(&mut Lz4Reader::new(src)),
        "zst" => drain(&mut ZstdReader::new(src).expect("zstd")),
        _ => drain(&mut Bzip2Reader::new(Box::new(src))),
    };
    format!("{}\t{:08x}\t{}\t{}", total, sum, n.load(Ordering::SeqCst), errs)
}

// The objects whose damage is inside the entropy coded part of a zstd block (zstd_text_gaps.txt): libzstd words those errors,
// klauspost words them differently (huff0 / fse / sequence decoder). What is delivered and what is read from the source must
// still be the same.
fn text_gap(name: &str, go: &str, rs: &str) -> bool {
    let cut = |s: &str| s.splitn(4, '\t').take(3).collect::<Vec<_>>().join("\t");
    GAPS.lines().any(|g| g == name) && cut(go) == cut(rs)
}

#[test]
fn codecs_match_go() {
    let fx: Value = serde_json::from_str(FIXTURE).unwrap();
    let fuzz: Value = serde_json::from_str(FUZZ).unwrap();
    let b64 = base64::engine::general_purpose::STANDARD;
    let mut bad = Vec::new();
    let (mut checked, mut gaps) = (0, 0);
    for line in ANSWERS.lines() {
        let (name, rest) = line.split_once('\t').unwrap();
        let (c, want) = rest.split_once('\t').unwrap();
        let obj = fx["objects"][name].as_str().or_else(|| fuzz["objects"][name].as_str());
        let data = b64.decode(obj.unwrap_or_else(|| panic!("object {}", name))).unwrap();
        let got = answer(c, data);
        checked += 1;
        if got != want {
            if text_gap(name, want, &got) {
                gaps += 1;
            } else {
                bad.push(format!("{}\n   go  : {}\n   rust: {}", name, want, got));
            }
        }
    }
    assert!(checked > 500, "{} objects", checked);
    assert!(bad.is_empty(), "{} of {} objects differ from Go ({} zstd texts aside):\n{}", bad.len(), checked, gaps, bad.join("\n"));
}
