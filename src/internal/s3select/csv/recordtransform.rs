//! PORT OF go-src/internal/s3select/csv/recordtransform.go (94 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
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
        let mut n: usize;
        if rr.useOneByte {
            p[0] = rr.oneByte[0];
            rr.useOneByte = false;
            n = rr.reader.read(&mut p[1..])?;
            n += 1;
        } else {
            n = rr.reader.read(p)?;
            if n == 0 {
                // err != nil (io.EOF): return n, err
                return Ok(n);
            }
        }

        // Do nothing if record-delimiter is already newline.
        if rr.recordDelimiter.as_slice() == b"\n" {
            return Ok(n);
        }

        // Change record delimiters to newline.
        if rr.recordDelimiter.len() == 1 {
            let mut idx: usize = 0;
            while idx < p.len() {
                let i = bytes_Index(&p[idx..], &rr.recordDelimiter);
                if i < 0 {
                    break;
                }
                idx += i as usize;
                p[idx] = b'\n';
            }
            return Ok(n);
        }

        // 2 characters...
        // p = append(p[:idx+1], p[idx+2:]...) shrinks the slice in place; plen tracks len(p).
        let mut plen: usize = p.len();
        let mut idx: usize = 0;
        while idx < plen {
            let i = bytes_Index(&p[idx..plen], &rr.recordDelimiter);
            if i < 0 {
                break;
            }
            idx += i as usize;

            p[idx] = b'\n';
            p.copy_within(idx + 2..plen, idx + 1);
            plen -= 1;
            n -= 1;
        }

        if p[n - 1] != rr.recordDelimiter[0] {
            return Ok(n);
        }

        match rr.reader.read(&mut rr.oneByte) {
            Err(_) => return Ok(n), // TODO(port): Go returns (n, err) together
            Ok(0) => return Ok(n),  // io.EOF: Go returns (n, io.EOF) together
            Ok(_) => {}
        }

        if rr.oneByte[0] == rr.recordDelimiter[1] {
            p[n - 1] = b'\n';
            return Ok(n);
        }

        rr.useOneByte = true;
        Ok(n)
    }
}
