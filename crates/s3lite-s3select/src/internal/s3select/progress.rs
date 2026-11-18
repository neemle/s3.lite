//! PORT OF go-src/internal/s3select/progress.go (171 lines)
#![warn(unused_must_use)]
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

pub(crate) struct CountUpReader {
    pub reader: PMutex<Box<dyn Read + Send>>,
    pub bytes_read: AtomicI64,
}

impl CountUpReader {
    pub fn read_into(&self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let result = self.reader.lock().read(buffer);
        let n = match &result {
            Ok(n) => *n,
            Err(_) => 0,
        };
        self.bytes_read.fetch_add(n as i64, Ordering::SeqCst);
        result
    }

    pub(crate) fn bytes_read(&self) -> i64 {
        self.bytes_read.load(Ordering::SeqCst)
    }
}

/// BytesRead on a possibly-nil *countUpReader
pub(crate) fn count_up_reader_bytes_read(reader: &Option<Arc<CountUpReader>>) -> i64 {
    match reader {
        None => 0,
        Some(reader) => reader.bytes_read(),
    }
}

/// Read adapter so an Arc<countUpReader> can be used as an io.Reader.
pub(crate) struct CountUpReaderHandle(pub Arc<CountUpReader>);

impl Read for CountUpReaderHandle {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        self.0.read_into(buffer)
    }
}

pub(crate) fn new_count_up_reader(reader: Box<dyn Read + Send>) -> Arc<CountUpReader> {
    Arc::new(CountUpReader {
        reader: PMutex::new(reader),
        bytes_read: AtomicI64::new(0),
    })
}

/// shared handle to the underlying io.ReadCloser (read through scannedReader, closed through progressReader.rc)
pub(crate) struct SharedReadCloser(pub Arc<PMutex<Box<dyn IoReadCloser + Send>>>);

impl Read for SharedReadCloser {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        self.0.lock().read(buffer)
    }
}

pub(crate) struct ProgressReaderState {
    pub closer: Option<Box<dyn IoCloser + Send>>,
    pub closed: bool,
}

pub struct ProgressReader {
    pub rc: Arc<PMutex<Box<dyn IoReadCloser + Send>>>,
    pub(crate) scanned_reader: Option<Arc<CountUpReader>>,
    pub(crate) processed_reader: Option<Arc<CountUpReader>>,

    // closedMu protects closer and closed
    pub(crate) closed_mu: PMutex<ProgressReaderState>,
}

impl ProgressReader {
    pub fn read_into(&self, buffer: &mut [u8]) -> std::io::Result<usize> {
        // This ensures that Close will block until Read has completed.
        // This allows another goroutine to close the reader.
        let state = self.closed_mu.lock();
        if state.closed {
            return Err(std::io::Error::new(std::io::ErrorKind::Other, "progressReader: read after Close"));
        }
        self.processed_reader.as_ref().unwrap().read_into(buffer)
    }

    pub fn close(&self) -> Result<()> {
        let mut state = self.closed_mu.lock();
        if state.closed {
            return Ok(());
        }
        state.closed = true;
        if let Some(closer) = state.closer.as_mut() {
            let _ = closer.close();
        }
        self.rc.lock().close()
    }

    pub fn stats(&self) -> (i64, i64) {
        (count_up_reader_bytes_read(&self.scanned_reader), count_up_reader_bytes_read(&self.processed_reader))
    }
}

/// Read/Close adapter so an Arc<progressReader> can be handed out as an io.ReadCloser.
pub struct ProgressReaderHandle(pub Arc<ProgressReader>);

impl Read for ProgressReaderHandle {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        self.0.read_into(buffer)
    }
}

impl IoCloser for ProgressReaderHandle {
    fn close(&mut self) -> Result<()> {
        self.0.close()
    }
}

pub fn new_progress_reader(rc: Option<Box<dyn IoReadCloser + Send>>, comp_type: CompressionType) -> Result<Arc<ProgressReader>> {
    let Some(rc) = rc else { return Err(anyhow!("newProgressReader: nil reader provided")) };
    let rc = Arc::new(PMutex::new(rc));
    let scanned_reader = new_count_up_reader(Box::new(SharedReadCloser(rc.clone())));
    let mut pr = ProgressReader {
        rc: rc,
        scanned_reader: Some(scanned_reader.clone()),
        processed_reader: None,
        closed_mu: PMutex::new(ProgressReaderState { closer: None, closed: false }),
    };
    let reader = decompress_reader(&pr, CountUpReaderHandle(scanned_reader), comp_type)?;
    pr.processed_reader = Some(new_count_up_reader(reader));

    Ok(Arc::new(pr))
}

// the reader that decompresses `src` (a compType stream); readers that need closing register their closer on `pr`
fn decompress_reader(pr: &ProgressReader, source: CountUpReaderHandle, comp_type: CompressionType) -> Result<Box<dyn Read + Send>> {
    if comp_type == NONE_TYPE {
        return Ok(Box::new(source));
    }
    if comp_type == GZIP_TYPE {
        return gzip_reader(pr, source, comp_type);
    }
    if comp_type == BZIP2_TYPE {
        return Ok(bzip2_reader(pr, source));
    }
    if comp_type == ZSTD_TYPE {
        return zstd_reader(pr, source, comp_type);
    }
    if comp_type == LZ4_TYPE {
        return Ok(Box::new(Lz4Reader::new(source)));
    }
    if comp_type == S2_TYPE {
        // s2.NewReader(scannedReader): decodes both S2 and Snappy framed streams.
        return Ok(Box::new(s2::new_reader_sync(source)));
    }
    if comp_type == SNAPPY_TYPE {
        // s2.NewReader(scannedReader, s2.ReaderMaxBlockSize(64<<10))
        return Ok(Box::new(s2::new_reader_sync_opts(source, vec![s2::reader_max_block_size(64 << 10)])));
    }
    Err(err_invalid_compression_format(Some(anyhow!("unknown compression type '{}'", comp_type.0))).into())
}

fn gzip_reader(pr: &ProgressReader, source: CountUpReaderHandle, comp_type: CompressionType) -> Result<Box<dyn Read + Send>> {
    // gzip.NewReader (pgzip) reads the header eagerly
    let gzr = match gzip_new_reader(Box::new(source)) {
        Ok(gzr) => gzr,
        Err(error) if error == CompErr::Header || error == CompErr::Checksum => {
            return Err(err_invalid_compression(Some(error.into()), comp_type).into());
        }
        Err(error) => return Err(err_truncated_input(Some(error.into())).into()),
    };
    // pr.closer = gzr  (flate2 decoders have no Close)
    pr.closed_mu.lock().closer = Some(Box::new(NopReadCloser { fn_: None }));
    Ok(Box::new(gzr))
}

fn bzip2_reader(pr: &ProgressReader, source: CountUpReaderHandle) -> Box<dyn Read + Send> {
    let cancel = CancellationToken::new();
    // TODO(port): pbzip2.NewReader(ctx, scannedReader, DecompressionOptions(BZConcurrency, BZConcurrencyPool(bz2Limiter)))
    let reader = Box::new(Bzip2Reader::new(Box::new(source)));
    pr.closed_mu.lock().closer = Some(Box::new(NopReadCloser { fn_: Some(Box::new(move || cancel.cancel())) }));
    reader
}

fn zstd_reader(pr: &ProgressReader, source: CountUpReaderHandle, comp_type: CompressionType) -> Result<Box<dyn Read + Send>> {
    // Set a max window of 64MB. More than reasonable.
    // TODO(port): zstd.WithDecoderConcurrency(2)
    let zr = match ZstdReader::new(source) {
        Ok(zr) => zr,
        Err(error) => return Err(err_invalid_compression(Some(error.into()), comp_type).into()),
    };
    // pr.closer = zr.IOReadCloser()
    pr.closed_mu.lock().closer = Some(Box::new(NopReadCloser { fn_: None }));
    Ok(Box::new(zr))
}

pub(crate) struct NopReadCloser {
    pub fn_: Option<Box<dyn FnOnce() + Send>>,
}

impl Read for NopReadCloser {
    fn read(&mut self, _p: &mut [u8]) -> std::io::Result<usize> {
        panic!("should not be called")
    }
}

impl IoCloser for NopReadCloser {
    fn close(&mut self) -> Result<()> {
        if let Some(f) = self.fn_.take() {
            f();
        }
        self.fn_ = None;
        Ok(())
    }
}
