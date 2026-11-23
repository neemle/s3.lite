//! PORT OF go-src/internal/s3select/progress.go (171 lines)
#![warn(unused_must_use)]
use crate::internal::s3select::bzip2pb::Bzip2Reader;
use crate::internal::s3select::comperr::CompErr;
use crate::internal::s3select::errors::{err_invalid_compression, err_truncated_input};
use crate::internal::s3select::gzipreader::gzip_new_reader;
use crate::internal::s3select::lz4frame::Lz4Reader;
use crate::internal::s3select::select::{CompressionType, RecordReader};
use crate::internal::s3select::zstdframe::ZstdReader;
use crate::prelude::Result;
use std::sync::Arc;
use base64::Engine as _;
use serde::de::Error as _;

use std::io::Read;
use std::sync::atomic::{AtomicI64, Ordering};

use parking_lot::Mutex as PMutex;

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
    reader: PMutex<Box<dyn Read + Send>>,
    bytes_read: AtomicI64,
}

impl CountUpReader {
    fn new(reader: Box<dyn Read + Send>) -> Arc<CountUpReader> {
        Arc::new(CountUpReader { reader: PMutex::new(reader), bytes_read: AtomicI64::new(0) })
    }

    fn read_into(&self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let result = self.reader.lock().read(buffer);
        let count = result.as_ref().map_or(0, |count| *count);
        self.bytes_read.fetch_add(count as i64, Ordering::SeqCst);
        result
    }

    fn bytes_read(&self) -> i64 {
        self.bytes_read.load(Ordering::SeqCst)
    }
}

/// Read adapter so an Arc<countUpReader> can be used as an io.Reader.
struct CountUpReaderHandle(Arc<CountUpReader>);

impl Read for CountUpReaderHandle {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        self.0.read_into(buffer)
    }
}

/// shared handle to the underlying io.ReadCloser (read through scannedReader, closed through progressReader.rc)
struct SharedReadCloser(Arc<PMutex<Box<dyn IoReadCloser + Send>>>);

impl Read for SharedReadCloser {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        self.0.lock().read(buffer)
    }
}

/// The object as the records are read from it: the (decompressed) bytes of the scan range and the counts of the bytes
/// scanned (compressed) and processed (decompressed) so far.
pub(crate) struct ProgressReader {
    source: Arc<PMutex<Box<dyn IoReadCloser + Send>>>,
    scanned_reader: Arc<CountUpReader>,
    processed_reader: Arc<CountUpReader>,
    // protects the reads from a close: Close blocks until a Read has completed
    closed: PMutex<bool>,
}

impl ProgressReader {
    fn read_into(&self, buffer: &mut [u8]) -> std::io::Result<usize> {
        // (a reader that is closed is stopped before: the lock keeps a close from running in the middle of a read)
        let _open = self.closed.lock();
        self.processed_reader.read_into(buffer)
    }

    pub(crate) fn close(&self) -> Result<()> {
        let mut closed = self.closed.lock();
        if *closed {
            return Ok(());
        }
        *closed = true;
        self.source.lock().close()
    }

    /// The bytes scanned and processed so far.
    pub(crate) fn stats(&self) -> (i64, i64) {
        (self.scanned_reader.bytes_read(), self.processed_reader.bytes_read())
    }
}

/// Read/Close adapter so an Arc<progressReader> can be handed out as an io.ReadCloser.
pub(crate) struct ProgressReaderHandle(pub Arc<ProgressReader>);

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

pub(crate) fn new_progress_reader(source: Box<dyn IoReadCloser + Send>, compression_type: CompressionType) -> Result<Arc<ProgressReader>> {
    let source = Arc::new(PMutex::new(source));
    let scanned_reader = CountUpReader::new(Box::new(SharedReadCloser(source.clone())));
    let processed_reader = CountUpReader::new(decompress_reader(CountUpReaderHandle(scanned_reader.clone()), compression_type)?);
    Ok(Arc::new(ProgressReader { source, scanned_reader, processed_reader, closed: PMutex::new(false) }))
}

// the reader that decompresses `source`, a stream of the given compression type
fn decompress_reader(source: CountUpReaderHandle, compression_type: CompressionType) -> Result<Box<dyn Read + Send>> {
    Ok(match compression_type {
        CompressionType::None => Box::new(source),
        CompressionType::Gzip => gzip_reader(source)?,
        CompressionType::Bzip2 => Box::new(Bzip2Reader::new(Box::new(source))),
        // Set a max window of 64MB. More than reasonable.
        CompressionType::Zstd => Box::new(ZstdReader::new(source)),
        CompressionType::Lz4 => Box::new(Lz4Reader::new(source)),
        // s2.NewReader(scannedReader): decodes both S2 and Snappy framed streams.
        CompressionType::S2 => Box::new(s2::new_reader_sync(source)),
        // s2.NewReader(scannedReader, s2.ReaderMaxBlockSize(64<<10))
        CompressionType::Snappy => Box::new(s2::new_reader_sync_opts(source, vec![s2::reader_max_block_size(64 << 10)])),
    })
}

fn gzip_reader(source: CountUpReaderHandle) -> Result<Box<dyn Read + Send>> {
    // gzip.NewReader (pgzip) reads the header eagerly
    match gzip_new_reader(Box::new(source)) {
        Ok(reader) => Ok(Box::new(reader)),
        Err(CompErr::Header) => Err(err_invalid_compression(Some(CompErr::Header.into()), CompressionType::Gzip).into()),
        Err(error) => Err(err_truncated_input(Some(error.into())).into()),
    }
}

