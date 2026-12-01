//! PORT OF go-src/internal/bpool/bpool.go (117 lines)
#![warn(unused_must_use)]
use std::collections::VecDeque;

#[cfg(test)]
mod tests;

// Copyright (c) 2015-2021 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
// (GNU AGPLv3, see original source header)

// "github.com/klauspost/reedsolomon" -> reedsolomon.AllocAligned replaced by plain Vec::with_capacity
// TODO(port): reedsolomon.AllocAligned gives 64-byte aligned buffers; plain Vec is used here.
fn alloc_aligned(n: usize, each: usize) -> Vec<Vec<u8>> {
    let mut out = Vec::with_capacity(n);
    for _ in 0..n {
        let mut buffer: Vec<u8> = Vec::with_capacity(each);
        buffer.resize(each, 0);
        out.push(buffer);
    }
    out
}

/// BytePoolCap implements a leaky pool of []byte in the form of a bounded channel.
pub struct BytePoolCap {
    // c: chan []byte (bounded channel, capacity == maxSize)
    pub chunks: parking_lot::Mutex<VecDeque<Vec<u8>>>,
    pub c_cap: usize,
    pub w: usize,
    pub wcap: usize,
}

/// NewBytePoolCap creates a new BytePool bounded to the given maxSize, with new
/// byte arrays sized based on width.
pub fn new_byte_pool_cap(max_size: u64, width: isize, capwidth: isize) -> BytePoolCap {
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
        chunks: parking_lot::Mutex::new(VecDeque::new()),
        c_cap: max_size as usize,
        w: width as usize,
        wcap: capwidth as usize,
    }
}

impl BytePoolCap {
    /// Populate - populates and pre-warms the byte pool, this function is non-blocking.
    pub fn populate(&self) {
        for mut buffer in alloc_aligned(self.c_cap, self.wcap) {
            buffer.truncate(self.w);
            self.put(buffer);
        }
    }

    /// Get gets a []byte from the BytePool, or creates a new one if none are
    /// available in the pool.
    pub fn get_value(&self) -> Vec<u8> {
        // (Go: `if bp == nil { return nil }` - no nil receivers in Rust)
        let popped = self.chunks.lock().pop_front();
        popped.unwrap_or_else(|| {
            // create new aligned buffer
            let mut block = alloc_aligned(1, self.wcap).remove(0);
            block.truncate(self.w);
            block
        })
    }

    /// Put returns the given Buffer to the BytePool.
    pub fn put(&self, mut bytes: Vec<u8>) {
        // (Go: `if bp == nil { return }` - no nil receivers in Rust)

        if bytes.capacity() != self.wcap {
            // someone tried to put back buffer which is not part of this buffer pool
            // we simply don't put this back into pool, a modified buffer provided
            // by this package is no more usable, callers make sure to not modify
            // the capacity of the buffer.
            return;
        }

        let mut chunks = self.chunks.lock();
        if chunks.len() < self.c_cap {
            // buffer went back into pool
            bytes.resize(self.w, 0);
            chunks.push_back(bytes);
        } else {
            // buffer didn't go back into pool, just discard
        }
    }

    /// Width returns the width of the byte arrays in this pool.
    pub fn width(&self) -> usize {
        self.w
    }

    /// WidthCap returns the cap width of the byte arrays in this pool.
    pub fn width_cap(&self) -> usize {
        self.wcap
    }

    /// CurrentSize returns current size of buffer pool
    pub fn current_size(&self) -> usize {
        self.chunks.lock().len() * self.w
    }
}
