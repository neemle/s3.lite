use parking_lot::Mutex as PMutex;
use crate::vendor::csvparser as csv;
use crate::internal::s3select::csv::args::{FileHeaderInfo, ReaderArgs};
use crate::prelude::{Error, Result};
use std::collections::HashMap;
use std::io::Read;
use std::sync::Arc;
use crossbeam_channel::{Receiver, Sender, bounded, select};
use crate::internal::bpool;
use crate::internal::ioutil::IoReadCloser;
use crate::internal::s3select::csv::errors::{
    err_csv_parsing_error, err_invalid_text_encoding_error, err_line_too_long,
    err_over_max_record_size,
};
use crate::internal::s3select::csv::record::Record;
use crate::internal::s3select::csv::recordtransform::RecordTransform;
use s3lite_errkit::Shared;
use crate::internal::s3select::sql;
use crate::internal::s3select::csv::reader::bufio_err::BufioErr;

/// bufio.Reader - only the parts used here (ReadSlice and Read).
pub(crate) struct BufioReader {
    pub(super) buf: Vec<u8>,
    pub(super) rd: Box<dyn Read + Send>,
    pub(super) read_pos: usize,
    pub(super) w: usize,
    pub(super) err: Option<std::io::Error>,
}

impl BufioReader {
pub(super) fn fill(&mut self) {
        // Slide existing data to beginning.
        if self.read_pos > 0 {
            self.buf.copy_within(self.read_pos..self.w, 0);
            self.w -= self.read_pos;
            self.read_pos = 0;
        }

        // Read new data (Go retries a Read returning no data and no error; std's Ok(0) is the end of the input).
        match self.rd.read(&mut self.buf[self.w..]) {
            Ok(0) => self.err = Some(std::io::Error::new(std::io::ErrorKind::UnexpectedEof, "EOF")),
            Ok(n) => self.w += n,
            Err(error) => self.err = Some(error),
        }
    }

pub(super) fn read_err(&mut self) -> Option<std::io::Error> {
        self.err.take()
    }

/// ReadSlice reads until the first occurrence of delim in the input.
    /// The returned data is a copy (Go returns a slice of the internal buffer).
    pub(crate) fn read_slice(&mut self, delim: u8) -> (Vec<u8>, Option<BufioErr>) {
        let mut search_start = 0; // search start index
        let line: Vec<u8>;
        let mut err: Option<BufioErr> = None;
        loop {
            // Search buffer.
            if let Some(i) = self.buf[self.read_pos + search_start..self.w].iter().position(|&byte| byte == delim) {
                let i = i + search_start;
                line = self.buf[self.read_pos..self.read_pos + i + 1].to_vec();
                self.read_pos += i + 1;
                break;
            }

            // Pending error?
            if self.err.is_some() {
                line = self.buf[self.read_pos..self.w].to_vec();
                self.read_pos = self.w;
                err = self.read_err().map(|error| BufioErr::Other(Error::new(error)));
                break;
            }

            // Buffer full?
            if self.w - self.read_pos >= self.buf.len() {
                self.read_pos = self.w;
                line = self.buf.clone();
                err = Some(BufioErr::ErrBufferFull);
                break;
            }

            search_start = self.w - self.read_pos; // do not rescan area we scanned before

            self.fill(); // buffer is not full
        }
        (line, err)
    }
}

impl Read for BufioReader {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        // (the splitter reads the bytes to skip, 128 KiB, from a buffer of 256 KiB: a read of the buffer is a small one,
        // and a pending error was taken by the search of the line before)
        if self.read_pos == self.w {
            // One read.
            self.read_pos = 0;
            self.w = 0;
            let n = self.rd.read(&mut self.buf)?;
            if n == 0 {
                return Ok(0);
            }
            self.w += n;
        }

        // copy as much as we can
        let n = std::cmp::min(buffer.len(), self.w - self.read_pos);
        buffer[..n].copy_from_slice(&self.buf[self.read_pos..self.read_pos + n]);
        self.read_pos += n;
        Ok(n)
    }
}
