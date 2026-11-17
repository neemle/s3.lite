//! PORT OF go-src/internal/s3select/csv/recordtransform.go (94 lines)
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use std::io::Read;

// Copyright (c) 2015-2021 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
// (GNU AGPLv3, see original source header)

/// bytes.Index
fn bytes_Index(s: &[u8], sep: &[u8]) -> isize {
    if sep.is_empty() {
        return 0;
    }
    if s.len() < sep.len() {
        return -1;
    }
    match s.windows(sep.len()).position(|w| w == sep) {
        Some(i) => i as isize,
        None => -1,
    }
}

/// recordTransform will convert records to always have newline records.
pub struct recordTransform {
    pub reader: Box<dyn Read + Send>,
    // recordDelimiter can be up to 2 characters.
    pub recordDelimiter: Vec<u8>,
    pub oneByte: Vec<u8>,
    pub useOneByte: bool,
}

impl Read for recordTransform {
    /// Read: Go's (n, err) pair maps to Ok(n) / Err(err); io.EOF is Ok(0).
    fn read(&mut self, p: &mut [u8]) -> std::io::Result<usize> {
        let rr = self;
        let n = rr.fill(p)?;
        if n == 0 {
            // err != nil (io.EOF): return n, err
            return Ok(n);
        }

        // Do nothing if record-delimiter is already newline.
        if rr.recordDelimiter.as_slice() == b"\n" {
            return Ok(n);
        }

        // Change record delimiters to newline.
        if rr.recordDelimiter.len() == 1 {
            replaceDelimiter(p, &rr.recordDelimiter);
            return Ok(n);
        }

        // 2 characters...
        let n = collapseDelimiter(p, &rr.recordDelimiter, n);
        Ok(rr.finishSplitDelimiter(p, n))
    }
}

impl recordTransform {
    // reads the next bytes of the input into `p`, after the byte kept from the previous read (if any)
    fn fill(&mut self, p: &mut [u8]) -> std::io::Result<usize> {
        if !self.useOneByte {
            return self.reader.read(p);
        }
        p[0] = self.oneByte[0];
        self.useOneByte = false;
        Ok(self.reader.read(&mut p[1..])? + 1)
    }

    // A two-byte delimiter may be cut in half at the end of the block: look at the next byte to find out.
    fn finishSplitDelimiter(&mut self, p: &mut [u8], n: usize) -> usize {
        if p[n - 1] != self.recordDelimiter[0] {
            return n;
        }

        match self.reader.read(&mut self.oneByte) {
            Err(_) => return n, // TODO(port): Go returns (n, err) together
            Ok(0) => return n,  // io.EOF: Go returns (n, io.EOF) together
            Ok(_) => {}
        }

        if self.oneByte[0] == self.recordDelimiter[1] {
            p[n - 1] = b'\n';
            return n;
        }

        self.useOneByte = true;
        n
    }
}

// every occurrence of the one-byte record delimiter becomes a newline
fn replaceDelimiter(p: &mut [u8], delimiter: &[u8]) {
    let mut idx: usize = 0;
    while idx < p.len() {
        let i = bytes_Index(&p[idx..], delimiter);
        if i < 0 {
            break;
        }
        idx += i as usize;
        p[idx] = b'\n';
    }
}

// every two-byte record delimiter becomes one newline; returns the shortened length `n` of the data.
// p = append(p[:idx+1], p[idx+2:]...) shrinks the slice in place; plen tracks len(p).
fn collapseDelimiter(p: &mut [u8], delimiter: &[u8], mut n: usize) -> usize {
    let mut plen: usize = p.len();
    let mut idx: usize = 0;
    while idx < plen {
        let i = bytes_Index(&p[idx..plen], delimiter);
        if i < 0 {
            break;
        }
        idx += i as usize;

        p[idx] = b'\n';
        p.copy_within(idx + 2..plen, idx + 1);
        plen -= 1;
        n -= 1;
    }
    n
}
