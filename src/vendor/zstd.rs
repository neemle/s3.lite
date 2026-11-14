//! vendor shim `zstd` (owner: G3) -- github.com/klauspost/compress/zstd over the `zstd` crate (0.13).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;
use super::errors::SentinelErr;
use std::io::{BufReader, Read, Write};

pub static ErrReservedBlockType: SentinelErr = SentinelErr::new("invalid input: reserved block type encountered");
pub static ErrCompressedSizeTooBig: SentinelErr = SentinelErr::new("invalid input: compressed size too big");
pub static ErrBlockTooSmall: SentinelErr = SentinelErr::new("block too small");
pub static ErrUnexpectedBlockSize: SentinelErr = SentinelErr::new("unexpected block size");
pub static ErrMagicMismatch: SentinelErr = SentinelErr::new("invalid input: magic number mismatch");
pub static ErrWindowSizeExceeded: SentinelErr = SentinelErr::new("window size exceeded");
pub static ErrWindowSizeTooSmall: SentinelErr = SentinelErr::new("invalid input: window size was too small");
pub static ErrDecoderSizeExceeded: SentinelErr = SentinelErr::new("decompressed size exceeds configured limit");
pub static ErrUnknownDictionary: SentinelErr = SentinelErr::new("unknown dictionary");
pub static ErrFrameSizeExceeded: SentinelErr = SentinelErr::new("frame size exceeds maximum allowed size");
pub static ErrFrameSizeMismatch: SentinelErr = SentinelErr::new("frame size does not match size on disk");
pub static ErrCRCMismatch: SentinelErr = SentinelErr::new("CRC check failed");
pub static ErrDecoderClosed: SentinelErr = SentinelErr::new("decoder used after Close");
pub static ErrDecoderNilInput: SentinelErr = SentinelErr::new("nil input provided as reader");
pub static ErrEncoderClosed: SentinelErr = SentinelErr::new("encoder used after Close");

/// EncoderLevel predefines encoder compression levels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EncoderLevel(pub i32);
pub const SpeedFastest: EncoderLevel = EncoderLevel(1);
pub const SpeedDefault: EncoderLevel = EncoderLevel(3);
pub const SpeedBetterCompression: EncoderLevel = EncoderLevel(7);
pub const SpeedBestCompression: EncoderLevel = EncoderLevel(19);

/// EOption is an option for creating a encoder.
#[derive(Debug, Clone)]
pub enum EOption {
    Level(EncoderLevel),
    WindowSize(usize),
    Concurrency(usize),
    Other,
}
pub fn WithEncoderLevel(l: EncoderLevel) -> EOption { EOption::Level(l) }
pub fn WithWindowSize(n: usize) -> EOption { EOption::WindowSize(n) }
pub fn WithEncoderConcurrency(n: usize) -> EOption { EOption::Concurrency(n) }
pub fn WithEncoderCRC(b: bool) -> EOption { EOption::Other }
pub fn WithZeroFrames(b: bool) -> EOption { EOption::Other }

/// DOption is an option for creating a decoder.
#[derive(Debug, Clone)]
pub enum DOption {
    MaxWindow(u64),
    MaxMemory(u64),
    Concurrency(usize),
    Other,
}
pub fn WithDecoderMaxWindow(n: u64) -> DOption { DOption::MaxWindow(n) }
pub fn WithDecoderMaxMemory(n: u64) -> DOption { DOption::MaxMemory(n) }
pub fn WithDecoderConcurrency(n: usize) -> DOption { DOption::Concurrency(n) }
pub fn WithDecodeAllCapLimit(b: bool) -> DOption { DOption::Other }

/// Decoder provides decoding of zstandard streams (io.Reader).
pub struct Decoder<R: Read> {
    inner: Option<::zstd::stream::read::Decoder<'static, BufReader<R>>>,
}

/// NewReader creates a new decoder.
pub fn NewReader<R: Read>(r: R) -> Result<Decoder<R>> {
    NewReaderOpts(r, &[])
}

pub fn NewReaderOpts<R: Read>(r: R, opts: &[DOption]) -> Result<Decoder<R>> {
    // TODO(port): max window / memory / concurrency options are ignored
    let d = ::zstd::stream::read::Decoder::new(r)?;
    Ok(Decoder { inner: Some(d) })
}

impl<R: Read> Decoder<R> {
    /// Close will release all resources.
    pub fn Close(&mut self) {
        self.inner = None;
    }
    /// WriteTo writes data to w until there's no more data to write or when an error occurs.
    pub fn WriteTo(&mut self, w: &mut dyn Write) -> Result<i64> {
        Ok(std::io::copy(self, w)? as i64)
    }
}

impl<R: Read> Read for Decoder<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self.inner.as_mut() {
            Some(d) => d.read(buf),
            None => Err(std::io::Error::new(std::io::ErrorKind::Other, ErrDecoderClosed.message())),
        }
    }
}

/// DecodeAll allows stateless decoding of a blob of bytes; output is appended to dst.
pub fn DecodeAll(input: &[u8], mut dst: Vec<u8>) -> Result<Vec<u8>> {
    let out = ::zstd::stream::decode_all(input)?;
    dst.extend_from_slice(&out);
    Ok(dst)
}

/// Encoder provides encoding to Zstandard (io.Writer).
pub struct Encoder<W: Write> {
    inner: Option<::zstd::stream::write::Encoder<'static, W>>,
    level: i32,
}

/// NewWriter will create a new Zstandard encoder.
pub fn NewWriter<W: Write>(w: W, opts: &[EOption]) -> Result<Encoder<W>> {
    let mut level = SpeedDefault.0;
    for o in opts {
        if let EOption::Level(l) = o {
            level = l.0;
        }
    }
    // TODO(port): window size / concurrency options are ignored
    let e = ::zstd::stream::write::Encoder::new(w, level)?;
    Ok(Encoder { inner: Some(e), level })
}

impl<W: Write> Encoder<W> {
    /// Close will flush the final output and close the stream.
    pub fn Close(&mut self) -> Result<()> {
        if let Some(e) = self.inner.take() {
            e.finish()?;
        }
        Ok(())
    }
    pub fn Flush(&mut self) -> Result<()> {
        if let Some(e) = self.inner.as_mut() {
            e.flush()?;
        }
        Ok(())
    }
}

impl<W: Write> Write for Encoder<W> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        match self.inner.as_mut() {
            Some(e) => e.write(buf),
            None => Err(std::io::Error::new(std::io::ErrorKind::Other, ErrEncoderClosed.message())),
        }
    }
    fn flush(&mut self) -> std::io::Result<()> {
        match self.inner.as_mut() {
            Some(e) => e.flush(),
            None => Ok(()),
        }
    }
}

/// EncodeAll will encode all input in src and append it to dst.
pub fn EncodeAll(src: &[u8], mut dst: Vec<u8>) -> Vec<u8> {
    let out = ::zstd::stream::encode_all(src, SpeedDefault.0).unwrap_or_default();
    dst.extend_from_slice(&out);
    dst
}
