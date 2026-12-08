//! The decompressors of S3 Select against the reference ones (DOS-83): every compressed object of the end to end fixture (gzip
//! with flate errors of every kind, bzip2 blocks, lz4 frames with checksums, zstd frames cut or with a bad checksum) and damaged
//! copies of some of them (fuzz.json) is read to its end with 4 KiB reads, here and by the reference libraries
//! (tests/fixtures/reference_s3select_codecs/gen/): the number of bytes, their crc32, the number of bytes taken from the
//! source and the text of the error must be the same.
use base64::Engine;
use serde_json::Value;
use super::{gzip_new_reader, Bzip2Reader, CompErr, Lz4Reader, ZstdReader};
use std::io::Read;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

const FIXTURE: &str = include_str!("../../../tests/fixtures/reference_s3select_e2e/cases.json");
const ANSWERS: &str = include_str!("../../../tests/fixtures/reference_s3select_codecs/answers.tsv");
const FUZZ: &str = include_str!("../../../tests/fixtures/reference_s3select_codecs/fuzz.json");
const GAPS: &str = include_str!("../../../tests/fixtures/reference_s3select_codecs/zstd_text_gaps.txt");

struct Counter<R> {
    reader: R,
    n: Arc<AtomicUsize>,
}

impl<R: Read> Read for Counter<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let k = self.reader.read(buf)?;
        self.n.fetch_add(k, Ordering::SeqCst);
        Ok(k)
    }
}

fn drain(read: &mut dyn Read) -> (usize, u32, String) {
    let mut buffer = vec![0u8; 4096];
    let mut crc = flate2::Crc::new();
    let mut total = 0;
    loop {
        match read.read(&mut buffer) {
            Ok(0) => return (total, crc.sum(), "EOF".to_string()),
            Ok(n) => {
                crc.update(&buffer[..n]);
                total += n;
            }
            Err(error) => return (total, crc.sum(), CompErr::from_io(&error).map(std::string::ToString::to_string).unwrap_or_else(|| error.to_string())),
        }
    }
}

fn answer(codec: &str, data: Vec<u8>) -> String {
    let n = Arc::new(AtomicUsize::new(0));
    let source = Counter { reader: std::io::Cursor::new(data), n: n.clone() };
    let (total, sum, errs) = match codec {
        "gz" => match gzip_new_reader(Box::new(source)) {
            Err(error) => (0, 0, format!("NEW:{error}")),
            Ok(mut z) => drain(&mut z),
        },
        "lz4" => drain(&mut Lz4Reader::new(source)),
        "zst" => drain(&mut ZstdReader::new(source)),
        _ => drain(&mut Bzip2Reader::new(Box::new(source))),
    };
    format!("{}\t{:08x}\t{}\t{}", total, sum, n.load(Ordering::SeqCst), errs)
}

// The objects whose damage is inside the entropy coded part of a zstd block (zstd_text_gaps.txt): libzstd words those errors,
// klauspost words them differently (huff0 / fse / sequence decoder). What is delivered and what is read from the source must
// still be the same.
fn text_gap(name: &str, reference: &str, rs: &str) -> bool {
    let cut = |line: &str| line.splitn(4, '\t').take(3).collect::<Vec<_>>().join("\t");
    GAPS.lines().any(|gap| gap == name) && cut(reference) == cut(rs)
}

#[test]
fn codecs_match_the_reference() {
    let fx: Value = serde_json::from_str(FIXTURE).unwrap();
    let fuzz: Value = serde_json::from_str(FUZZ).unwrap();
    let b64 = base64::engine::general_purpose::STANDARD;
    let mut bad = Vec::new();
    let (mut checked, mut gaps) = (0, 0);
    for line in ANSWERS.lines() {
        let (name, rest) = line.split_once('\t').unwrap();
        let (codec, want) = rest.split_once('\t').unwrap();
        let object = fx["objects"][name].as_str().or_else(|| fuzz["objects"][name].as_str());
        let data = b64.decode(object.unwrap_or_else(|| panic!("object {name}"))).unwrap();
        let got = answer(codec, data);
        checked += 1;
        if got != want {
            if text_gap(name, want, &got) {
                gaps += 1;
            } else {
                bad.push(format!("{name}\n   go  : {want}\n   rust: {got}"));
            }
        }
    }
    assert!(checked > 500, "{checked} objects");
    assert!(bad.is_empty(), "{} of {} objects differ from the reference ({} zstd texts aside):\n{}", bad.len(), checked, gaps, bad.join("\n"));
}
