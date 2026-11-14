//! PORT OF go-src/internal/bpool/bpool.go (117 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// Copyright (c) 2015-2021 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
// (GNU AGPLv3, see original source header)

// "github.com/klauspost/reedsolomon" -> reedsolomon.AllocAligned replaced by plain Vec::with_capacity
// TODO(port): reedsolomon.AllocAligned gives 64-byte aligned buffers; plain Vec is used here.
fn AllocAligned(n: usize, each: usize) -> Vec<Vec<u8>> {
    let mut out = Vec::with_capacity(n);
    for _ in 0..n {
        let mut v: Vec<u8> = Vec::with_capacity(each);
        v.resize(each, 0);
        out.push(v);
    }
    out
}

/// BytePoolCap implements a leaky pool of []byte in the form of a bounded channel.
pub struct BytePoolCap {
    // c: chan []byte (bounded channel, capacity == maxSize)
    pub c: parking_lot::Mutex<VecDeque<Vec<u8>>>,
    pub c_cap: usize,
    pub w: usize,
    pub wcap: usize,
}

/// NewBytePoolCap creates a new BytePool bounded to the given maxSize, with new
/// byte arrays sized based on width.
pub fn NewBytePoolCap(maxSize: u64, width: isize, capwidth: isize) -> BytePoolCap {
    if capwidth <= 0 {
        panic!("total buffer capacity must be provided");
    }
    if capwidth < 64 {
        panic!("buffer capped with smaller than 64 bytes is not supported");
    }
    if width > capwidth {
        panic!("minimum buffer length cannot be > capacity of the buffer");
    }
    BytePoolCap {
        c: parking_lot::Mutex::new(VecDeque::new()),
        c_cap: maxSize as usize,
        w: width as usize,
        wcap: capwidth as usize,
    }
}

impl BytePoolCap {
    /// Populate - populates and pre-warms the byte pool, this function is non-blocking.
    pub fn Populate(&self) {
        for mut buf in AllocAligned(self.c_cap, self.wcap) {
            buf.truncate(self.w);
            self.Put(buf);
        }
    }

    /// Get gets a []byte from the BytePool, or creates a new one if none are
    /// available in the pool.
    pub fn Get(&self) -> Vec<u8> {
        // (Go: `if bp == nil { return nil }` - no nil receivers in Rust)
        let popped = self.c.lock().pop_front();
        match popped {
            Some(b) => {
                // reuse existing buffer
                b
            }
            None => {
                // create new aligned buffer
                let mut b = AllocAligned(1, self.wcap).remove(0);
                b.truncate(self.w);
                b
            }
        }
    }

    /// Put returns the given Buffer to the BytePool.
    pub fn Put(&self, mut b: Vec<u8>) {
        // (Go: `if bp == nil { return }` - no nil receivers in Rust)

        if b.capacity() != self.wcap {
            // someone tried to put back buffer which is not part of this buffer pool
            // we simply don't put this back into pool, a modified buffer provided
            // by this package is no more usable, callers make sure to not modify
            // the capacity of the buffer.
            return;
        }

        let mut c = self.c.lock();
        if c.len() < self.c_cap {
            // buffer went back into pool
            b.truncate(self.w);
            c.push_back(b);
        } else {
            // buffer didn't go back into pool, just discard
        }
    }

    /// Width returns the width of the byte arrays in this pool.
    pub fn Width(&self) -> usize {
        self.w
    }

    /// WidthCap returns the cap width of the byte arrays in this pool.
    pub fn WidthCap(&self) -> usize {
        self.wcap
    }

    /// CurrentSize returns current size of buffer pool
    pub fn CurrentSize(&self) -> usize {
        self.c.lock().len() * self.w
    }
}
