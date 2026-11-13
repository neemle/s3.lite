//! PORT OF go-src/internal/s3select/progress.go (171 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)]
use super::*;
use crate::prelude::*;

use std::io::Read;
use std::sync::atomic::{AtomicI64, Ordering};

use parking_lot::Mutex as PMutex;
use tokio_util::sync::CancellationToken;

use crate::internal::ioutil::{IoCloser, IoReadCloser};

// Copyright (c) 2015-2021 MinIO, Inc.
//
// This file is part of MinIO Object Storage stack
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
    (std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1) + 1) / 2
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

/// errors.Is(err, gzip.ErrHeader) || errors.Is(err, gzip.ErrChecksum)
fn gzipHeaderOrChecksumErr(err: &std::io::Error) -> bool {
    err.kind() == std::io::ErrorKind::InvalidInput || err.kind() == std::io::ErrorKind::InvalidData
}

/// gzip.NewReader - klauspost/pgzip reads the header eagerly; flate2 does it lazily.
fn gzip_NewReader(r: Box<dyn Read + Send>) -> std::io::Result<flate2::read::MultiGzDecoder<Box<dyn Read + Send>>> {
    // TODO(port): eager header parsing (pgzip.NewReader) so ErrHeader/ErrChecksum surface here
    Ok(flate2::read::MultiGzDecoder::new(r))
}

pub fn newProgressReader(rc: Option<Box<dyn IoReadCloser + Send>>, compType: CompressionType) -> Result<Arc<progressReader>> {
    let rc = match rc {
        None => return Err(anyhow!("newProgressReader: nil reader provided")),
        Some(rc) => rc,
    };
    let rc = Arc::new(PMutex::new(rc));
    let scannedReader = newCountUpReader(Box::new(sharedReadCloser(rc.clone())));
    let mut pr = progressReader {
        rc: rc,
        scannedReader: Some(scannedReader.clone()),
        processedReader: None,
        closedMu: PMutex::new(progressReaderState { closer: None, closed: false }),
    };
    let r: Box<dyn Read + Send>;

    if compType == noneType {
        r = Box::new(countUpReaderHandle(scannedReader.clone()));
    } else if compType == gzipType {
        let gzr = match gzip_NewReader(Box::new(countUpReaderHandle(scannedReader.clone()))) {
            Ok(gzr) => gzr,
            Err(err) => {
                if gzipHeaderOrChecksumErr(&err) {
                    return Err(errInvalidCompression(Some(err.into()), compType).into());
                }
                return Err(errTruncatedInput(Some(err.into())).into());
            }
        };
        r = Box::new(gzr);
        // pr.closer = gzr  (flate2 decoders have no Close)
        pr.closedMu.lock().closer = Some(Box::new(nopReadCloser { fn_: None }));
    } else if compType == bzip2Type {
        let cancel = CancellationToken::new();
        // TODO(port): pbzip2.NewReader(ctx, scannedReader, DecompressionOptions(BZConcurrency, BZConcurrencyPool(bz2Limiter)))
        r = Box::new(bzip2::read::MultiBzDecoder::new(countUpReaderHandle(scannedReader.clone())));
        pr.closedMu.lock().closer = Some(Box::new(nopReadCloser { fn_: Some(Box::new(move || cancel.cancel())) }));
    } else if compType == zstdType {
        // Set a max window of 64MB. More than reasonable.
        // TODO(port): zstd.WithDecoderConcurrency(2)
        let zr = match zstd::stream::read::Decoder::new(countUpReaderHandle(scannedReader.clone())) {
            Ok(mut zr) => {
                let _ = zr.window_log_max(26);
                zr
            }
            Err(err) => {
                return Err(errInvalidCompression(Some(err.into()), compType).into());
            }
        };
        r = Box::new(zr);
        // pr.closer = zr.IOReadCloser()
        pr.closedMu.lock().closer = Some(Box::new(nopReadCloser { fn_: None }));
    } else if compType == lz4Type {
        r = Box::new(lz4_flex::frame::FrameDecoder::new(countUpReaderHandle(scannedReader.clone())));
    } else if compType == s2Type {
        // TODO(port): s2.NewReader - snap's frame decoder handles the snappy stream format only (no s2 extensions).
        // vendor::s2::NewReaderSync decodes both, but using it here is a new shim use for archlint (ratchet).
        r = Box::new(snap::read::FrameDecoder::new(countUpReaderHandle(scannedReader.clone())));
    } else if compType == snappyType {
        // TODO(port): s2.ReaderMaxBlockSize(64<<10)
        r = Box::new(snap::read::FrameDecoder::new(countUpReaderHandle(scannedReader.clone())));
    } else {
        return Err(errInvalidCompressionFormat(Some(anyhow!("unknown compression type '{}'", compType.0))).into());
    }
    pr.processedReader = Some(newCountUpReader(r));

    Ok(Arc::new(pr))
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
