//! PORT OF go-src/internal/s3select/progress.go (171 lines)
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use std::io::Read;
use std::sync::atomic::{AtomicI64, Ordering};

use parking_lot::Mutex as PMutex;
use tokio_util::sync::CancellationToken;

use crate::internal::ioutil::{IoCloser, IoReadCloser};
use s3lite_s2 as s2;

// Copyright (c) 2015-2021 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU Affero General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU Affero General Public License for more details.
//
// You should have received a copy of the GNU Affero General Public License
// along with this program.  If not, see <http://www.gnu.org/licenses/>.

pub struct countUpReader {
    pub reader: PMutex<Box<dyn Read + Send>>,
    pub bytesRead: AtomicI64,
}

// Max bzip2 concurrency across calls. 50% of GOMAXPROCS.
// TODO(port): pbzip2.CreateConcurrencyPool((runtime.GOMAXPROCS(0) + 1) / 2) - parallel bzip2 not available; using the bzip2 crate.
pub static bz2Limiter: std::sync::LazyLock<usize> = std::sync::LazyLock::new(|| {
    std::thread::available_parallelism().map(std::num::NonZero::get).unwrap_or(1).div_ceil(2)
});

impl countUpReader {
    pub fn Read(&self, p: &mut [u8]) -> std::io::Result<usize> {
        let r = self.reader.lock().read(p);
        let n = match &r {
            Ok(n) => *n,
            Err(_) => 0,
        };
        self.bytesRead.fetch_add(n as i64, Ordering::SeqCst);
        r
    }

    pub fn BytesRead(&self) -> i64 {
        self.bytesRead.load(Ordering::SeqCst)
    }
}

/// BytesRead on a possibly-nil *countUpReader
pub fn countUpReader_BytesRead(r: &Option<Arc<countUpReader>>) -> i64 {
    match r {
        None => 0,
        Some(r) => r.BytesRead(),
    }
}

/// Read adapter so an Arc<countUpReader> can be used as an io.Reader.
pub struct countUpReaderHandle(pub Arc<countUpReader>);

impl Read for countUpReaderHandle {
    fn read(&mut self, p: &mut [u8]) -> std::io::Result<usize> {
        self.0.Read(p)
    }
}

pub fn newCountUpReader(reader: Box<dyn Read + Send>) -> Arc<countUpReader> {
    Arc::new(countUpReader {
        reader: PMutex::new(reader),
        bytesRead: AtomicI64::new(0),
    })
}

/// shared handle to the underlying io.ReadCloser (read through scannedReader, closed through progressReader.rc)
pub struct sharedReadCloser(pub Arc<PMutex<Box<dyn IoReadCloser + Send>>>);

impl Read for sharedReadCloser {
    fn read(&mut self, p: &mut [u8]) -> std::io::Result<usize> {
        self.0.lock().read(p)
    }
}

pub struct progressReaderState {
    pub closer: Option<Box<dyn IoCloser + Send>>,
    pub closed: bool,
}

pub struct progressReader {
    pub rc: Arc<PMutex<Box<dyn IoReadCloser + Send>>>,
    pub scannedReader: Option<Arc<countUpReader>>,
    pub processedReader: Option<Arc<countUpReader>>,

    // closedMu protects closer and closed
    pub closedMu: PMutex<progressReaderState>,
}

impl progressReader {
    pub fn Read(&self, p: &mut [u8]) -> std::io::Result<usize> {
        // This ensures that Close will block until Read has completed.
        // This allows another goroutine to close the reader.
        let st = self.closedMu.lock();
        if st.closed {
            return Err(std::io::Error::new(std::io::ErrorKind::Other, "progressReader: read after Close"));
        }
        self.processedReader.as_ref().unwrap().Read(p)
    }

    pub fn Close(&self) -> Result<()> {
        let mut st = self.closedMu.lock();
        if st.closed {
            return Ok(());
        }
        st.closed = true;
        if let Some(closer) = st.closer.as_mut() {
            let _ = closer.Close();
        }
        self.rc.lock().Close()
    }

    pub fn Stats(&self) -> (i64, i64) {
        (countUpReader_BytesRead(&self.scannedReader), countUpReader_BytesRead(&self.processedReader))
    }
}

/// Read/Close adapter so an Arc<progressReader> can be handed out as an io.ReadCloser.
pub struct progressReaderHandle(pub Arc<progressReader>);

impl Read for progressReaderHandle {
    fn read(&mut self, p: &mut [u8]) -> std::io::Result<usize> {
        self.0.Read(p)
    }
}

impl IoCloser for progressReaderHandle {
    fn Close(&mut self) -> Result<()> {
        self.0.Close()
    }
}

pub fn newProgressReader(rc: Option<Box<dyn IoReadCloser + Send>>, compType: CompressionType) -> Result<Arc<progressReader>> {
    let Some(rc) = rc else { return Err(anyhow!("newProgressReader: nil reader provided")) };
    let rc = Arc::new(PMutex::new(rc));
    let scannedReader = newCountUpReader(Box::new(sharedReadCloser(rc.clone())));
    let mut pr = progressReader {
        rc: rc,
        scannedReader: Some(scannedReader.clone()),
        processedReader: None,
        closedMu: PMutex::new(progressReaderState { closer: None, closed: false }),
    };
    let r = decompressReader(&pr, countUpReaderHandle(scannedReader), compType)?;
    pr.processedReader = Some(newCountUpReader(r));

    Ok(Arc::new(pr))
}

// the reader that decompresses `src` (a compType stream); readers that need closing register their closer on `pr`
fn decompressReader(pr: &progressReader, src: countUpReaderHandle, compType: CompressionType) -> Result<Box<dyn Read + Send>> {
    if compType == noneType {
        return Ok(Box::new(src));
    }
    if compType == gzipType {
        return gzipReader(pr, src, compType);
    }
    if compType == bzip2Type {
        return Ok(bzip2Reader(pr, src));
    }
    if compType == zstdType {
        return zstdReader(pr, src, compType);
    }
    if compType == lz4Type {
        return Ok(Box::new(Lz4Reader::new(src)));
    }
    if compType == s2Type {
        // s2.NewReader(scannedReader): decodes both S2 and Snappy framed streams.
        return Ok(Box::new(s2::NewReaderSync(src)));
    }
    if compType == snappyType {
        // s2.NewReader(scannedReader, s2.ReaderMaxBlockSize(64<<10))
        return Ok(Box::new(s2::NewReaderSyncOpts(src, vec![s2::ReaderMaxBlockSize(64 << 10)])));
    }
    Err(errInvalidCompressionFormat(Some(anyhow!("unknown compression type '{}'", compType.0))).into())
}

fn gzipReader(pr: &progressReader, src: countUpReaderHandle, compType: CompressionType) -> Result<Box<dyn Read + Send>> {
    // gzip.NewReader (pgzip) reads the header eagerly
    let gzr = match gzipNewReader(Box::new(src)) {
        Ok(gzr) => gzr,
        Err(err) if err == CompErr::Header || err == CompErr::Checksum => {
            return Err(errInvalidCompression(Some(err.into()), compType).into());
        }
        Err(err) => return Err(errTruncatedInput(Some(err.into())).into()),
    };
    // pr.closer = gzr  (flate2 decoders have no Close)
    pr.closedMu.lock().closer = Some(Box::new(nopReadCloser { fn_: None }));
    Ok(Box::new(gzr))
}

fn bzip2Reader(pr: &progressReader, src: countUpReaderHandle) -> Box<dyn Read + Send> {
    let cancel = CancellationToken::new();
    // TODO(port): pbzip2.NewReader(ctx, scannedReader, DecompressionOptions(BZConcurrency, BZConcurrencyPool(bz2Limiter)))
    let r = Box::new(Bzip2Reader::new(Box::new(src)));
    pr.closedMu.lock().closer = Some(Box::new(nopReadCloser { fn_: Some(Box::new(move || cancel.cancel())) }));
    r
}

fn zstdReader(pr: &progressReader, src: countUpReaderHandle, compType: CompressionType) -> Result<Box<dyn Read + Send>> {
    // Set a max window of 64MB. More than reasonable.
    // TODO(port): zstd.WithDecoderConcurrency(2)
    let zr = match ZstdReader::new(src) {
        Ok(zr) => zr,
        Err(err) => return Err(errInvalidCompression(Some(err.into()), compType).into()),
    };
    // pr.closer = zr.IOReadCloser()
    pr.closedMu.lock().closer = Some(Box::new(nopReadCloser { fn_: None }));
    Ok(Box::new(zr))
}

pub struct nopReadCloser {
    pub fn_: Option<Box<dyn FnOnce() + Send>>,
}

impl Read for nopReadCloser {
    fn read(&mut self, p: &mut [u8]) -> std::io::Result<usize> {
        panic!("should not be called")
    }
}

impl IoCloser for nopReadCloser {
    fn Close(&mut self) -> Result<()> {
        if let Some(f) = self.fn_.take() {
            f();
        }
        self.fn_ = None;
        Ok(())
    }
}
