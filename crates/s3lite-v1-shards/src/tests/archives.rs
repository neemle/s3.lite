//! Reading of the tracked sample volumes.

use flate2::read::GzDecoder;
use std::io::Read;

pub fn fixture(name: &str) -> Vec<u8> {
    let path = format!("{}/../../tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read(&path).unwrap_or_else(|error| panic!("{path}: {error}"))
}

/// A gzipped tar held in memory; enough of the format to look a short name up.
pub struct Volume(Vec<u8>);

fn text(field: &[u8]) -> &str {
    let end = field.iter().position(|byte| *byte == 0).unwrap_or(field.len());
    std::str::from_utf8(&field[..end]).unwrap_or_default()
}

fn octal(field: &[u8]) -> usize {
    usize::from_str_radix(text(field).trim(), 8).unwrap_or_default()
}

impl Volume {
    pub fn open(name: &str) -> Self {
        let mut tar = Vec::new();
        GzDecoder::new(fixture(name).as_slice())
            .read_to_end(&mut tar)
            .expect("a gzip stream");
        Self(tar)
    }

    pub fn file(&self, path: &str) -> &[u8] {
        let mut rest = self.0.as_slice();
        while rest.len() >= 512 {
            let (header, body) = rest.split_at(512);
            let size = octal(&header[124..136]);
            if text(&header[..100]).trim_start_matches("./") == path {
                return &body[..size];
            }
            rest = &body[size.next_multiple_of(512).min(body.len())..];
        }
        panic!("no {path} in the volume")
    }
}
