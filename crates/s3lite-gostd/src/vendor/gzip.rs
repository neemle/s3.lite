//! vendor shim `gzip` (owner: G2) -- stand-in for github.com/klauspost/compress/gzip (API of compress/gzip), over flate2.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;
use std::io::{Read, Write};

// These constants are copied from the flate package, so that code that imports "compress/gzip"
// does not also have to import "compress/flate".
pub const NoCompression: i32 = 0;
pub const BestSpeed: i32 = 1;
pub const BestCompression: i32 = 9;
pub const DefaultCompression: i32 = -1;
pub const ConstantCompression: i32 = -2;
pub const HuffmanOnly: i32 = -2;
pub const StatelessCompression: i32 = -3;

pub fn ErrChecksum() -> Error {
    anyhow!("gzip: invalid checksum")
}
pub fn ErrHeader() -> Error {
    anyhow!("gzip: invalid header")
}

fn level(l: i32) -> flate2::Compression {
    match l {
        -1 => flate2::Compression::default(),
        -2 | -3 | 0 => flate2::Compression::none(),
        n if (1..=9).contains(&n) => flate2::Compression::new(n as u32),
        _ => flate2::Compression::default(),
    }
}

/// The gzip file stores a header giving metadata about the compressed file.
#[derive(Clone, Debug, Default)]
pub struct Header {
    pub Comment: String,
    pub Extra: Vec<u8>,
    pub ModTime: Option<crate::domain::kernel::gotime::Time>,
    pub Name: String,
    pub OS: u8,
}

/// A Writer is an io.WriteCloser. Writes to a Writer are compressed and written to w.
pub struct Writer<W: Write> {
    pub Header: Header,
    lvl: i32,
    w: Option<W>,
    enc: Option<flate2::write::GzEncoder<W>>,
}

pub fn NewWriter<W: Write>(w: W) -> Writer<W> {
    Writer { Header: Header::default(), lvl: DefaultCompression, w: Some(w), enc: None }
}

pub fn NewWriterLevel<W: Write>(w: W, lvl: i32) -> Result<Writer<W>> {
    if lvl < StatelessCompression || lvl > BestCompression {
        bail!("gzip: invalid compression level: {}", lvl);
    }
    Ok(Writer { Header: Header::default(), lvl, w: Some(w), enc: None })
}

impl<W: Write> Writer<W> {
    fn enc(&mut self) -> &mut flate2::write::GzEncoder<W> {
        if self.enc.is_none() {
            let w = self.w.take().expect("gzip: writer closed");
            self.enc = Some(flate2::write::GzEncoder::new(w, level(self.lvl)));
        }
        self.enc.as_mut().unwrap()
    }
    pub fn Reset(&mut self, w: W) {
        self.enc = None;
        self.w = Some(w);
    }
    pub fn Write(&mut self, p: &[u8]) -> Result<usize> {
        self.enc().write_all(p)?;
        Ok(p.len())
    }
    pub fn Flush(&mut self) -> Result<()> {
        self.enc().flush()?;
        Ok(())
    }
    pub fn Close(&mut self) -> Result<()> {
        self.enc();
        if let Some(e) = self.enc.take() {
            self.w = Some(e.finish()?);
        }
        Ok(())
    }
}

impl<W: Write> Write for Writer<W> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.enc().write_all(buf)?;
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.enc().flush()
    }
}

/// A Reader is an io.Reader that can be read to retrieve uncompressed data from a gzip-format compressed file.
pub struct Reader<R: Read> {
    pub Header: Header,
    dec: flate2::read::MultiGzDecoder<R>,
}

pub fn NewReader<R: Read>(r: R) -> Result<Reader<R>> {
    let dec = flate2::read::MultiGzDecoder::new(r);
    Ok(Reader { Header: Header::default(), dec })
}

impl<R: Read> Reader<R> {
    pub fn Read(&mut self, p: &mut [u8]) -> Result<usize> {
        Ok(self.dec.read(p)?)
    }
    pub fn Close(&mut self) -> Result<()> {
        Ok(())
    }
}

impl<R: Read> Read for Reader<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.dec.read(buf)
    }
}
