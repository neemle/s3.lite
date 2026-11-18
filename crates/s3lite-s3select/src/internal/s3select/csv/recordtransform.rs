//! PORT OF go-src/internal/s3select/csv/recordtransform.go (94 lines)
#![warn(unused_must_use)]

use std::io::Read;

// Copyright (c) 2015-2021 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
// (GNU AGPLv3, see original source header)

/// bytes.Index
fn bytes_index(bytes: &[u8], sep: &[u8]) -> isize {
    if sep.is_empty() {
        return 0;
    }
    if bytes.len() < sep.len() {
        return -1;
    }
    match bytes.windows(sep.len()).position(|w| w == sep) {
        Some(i) => i as isize,
        None => -1,
    }
}

/// recordTransform will convert records to always have newline records.
pub(crate) struct RecordTransform {
    pub reader: Box<dyn Read + Send>,
    // recordDelimiter can be up to 2 characters.
    pub record_delimiter: Vec<u8>,
    pub one_byte: Vec<u8>,
    pub use_one_byte: bool,
}

impl Read for RecordTransform {
    /// Read: Go's (n, err) pair maps to Ok(n) / Err(err); io.EOF is Ok(0).
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let rr = self;
        let n = rr.fill(buffer)?;
        if n == 0 {
            // err != nil (io.EOF): return n, err
            return Ok(n);
        }

        // Do nothing if record-delimiter is already newline.
        if rr.record_delimiter.as_slice() == b"\n" {
            return Ok(n);
        }

        // Change record delimiters to newline.
        if rr.record_delimiter.len() == 1 {
            replace_delimiter(buffer, &rr.record_delimiter);
            return Ok(n);
        }

        // 2 characters...
        let n = collapse_delimiter(buffer, &rr.record_delimiter, n);
        Ok(rr.finish_split_delimiter(buffer, n))
    }
}

impl RecordTransform {
    // reads the next bytes of the input into `p`, after the byte kept from the previous read (if any)
    fn fill(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        if !self.use_one_byte {
            return self.reader.read(buffer);
        }
        buffer[0] = self.one_byte[0];
        self.use_one_byte = false;
        Ok(self.reader.read(&mut buffer[1..])? + 1)
    }

    // A two-byte delimiter may be cut in half at the end of the block: look at the next byte to find out.
    fn finish_split_delimiter(&mut self, buffer: &mut [u8], n: usize) -> usize {
        if buffer[n - 1] != self.record_delimiter[0] {
            return n;
        }

        match self.reader.read(&mut self.one_byte) {
            Err(_) => return n, // TODO(port): Go returns (n, err) together
            Ok(0) => return n,  // io.EOF: Go returns (n, io.EOF) together
            Ok(_) => {}
        }

        if self.one_byte[0] == self.record_delimiter[1] {
            buffer[n - 1] = b'\n';
            return n;
        }

        self.use_one_byte = true;
        n
    }
}

// every occurrence of the one-byte record delimiter becomes a newline
fn replace_delimiter(buffer: &mut [u8], delimiter: &[u8]) {
    let mut index: usize = 0;
    while index < buffer.len() {
        let i = bytes_index(&buffer[index..], delimiter);
        if i < 0 {
            break;
        }
        index += i as usize;
        buffer[index] = b'\n';
    }
}

// every two-byte record delimiter becomes one newline; returns the shortened length `n` of the data.
// p = append(p[:idx+1], p[idx+2:]...) shrinks the slice in place; plen tracks len(p).
fn collapse_delimiter(buffer: &mut [u8], delimiter: &[u8], mut n: usize) -> usize {
    let mut plen: usize = buffer.len();
    let mut index: usize = 0;
    while index < plen {
        let i = bytes_index(&buffer[index..plen], delimiter);
        if i < 0 {
            break;
        }
        index += i as usize;

        buffer[index] = b'\n';
        buffer.copy_within(index + 2..plen, index + 1);
        plen -= 1;
        n -= 1;
    }
    n
}
