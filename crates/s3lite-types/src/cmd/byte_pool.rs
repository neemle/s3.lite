//! The byte buffer pool of the grid and of the storage format code (Go: `internal/grid` `GetByteBuffer`,
//! `GetByteBufferCap`, `PutByteBuffer`).
//!
//! The pool lives here, below the grid, because the type stems (`FileInfo` data buffers) use it and cannot name the grid
//! crate; the grid re-exports it under its Go names. A buffer pool is a legitimately process-wide object (AppState design,
//! section 7): it only recycles allocations and cannot change a result.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::internal::bpool;
use std::sync::LazyLock;

// minBufferSize is the minimum buffer size.
// Buffers below this is not reused.
pub const minBufferSize: usize = 1 << 10;

// defaultBufferSize is the default buffer allocation size.
pub const defaultBufferSize: usize = 4 << 10;

// maxBufferSize is the maximum buffer size.
// Buffers larger than this is not reused.
pub const maxBufferSize: usize = 96 << 10;

// This is the assumed size of bigger buffers and allocation size.
pub const biggerBufMin: usize = 32 << 10;

// This is the maximum size of bigger buffers.
pub const biggerBufMax: usize = maxBufferSize;

pub static internalByteBuffer: LazyLock<bpool::Pool<Vec<u8>>> = LazyLock::new(|| {
    bpool::Pool {
        New: Some(Box::new(|| {
            let m: Vec<u8> = Vec::with_capacity(defaultBufferSize);
            m
        })),
        ..Default::default()
    }
});

pub static internal32KByteBuffer: LazyLock<bpool::Pool<Vec<u8>>> = LazyLock::new(|| {
    bpool::Pool {
        New: Some(Box::new(|| {
            let m: Vec<u8> = Vec::with_capacity(biggerBufMin);
            m
        })),
        ..Default::default()
    }
});

// GetByteBuffer returns a length 0 byte buffer (there is no minimum size). The Go package-level func variable that
// could replace it is not used by any caller, so the function is the pool itself.
pub fn GetByteBuffer() -> Vec<u8> {
    let mut b = internalByteBuffer.Get();
    b.clear();
    b
}

// GetByteBufferCap returns a length 0 byte buffer with at least the given capacity.
pub fn GetByteBufferCap(wantSz: usize) -> Vec<u8> {
    if wantSz < defaultBufferSize {
        let mut b = GetByteBuffer();
        b.clear();
        if b.capacity() >= wantSz {
            return b;
        }
        PutByteBuffer(b);
    }
    if wantSz <= maxBufferSize {
        let mut b = internal32KByteBuffer.Get();
        if b.capacity() >= wantSz {
            b.clear();
            return b;
        }
        internal32KByteBuffer.Put(b);
    }
    Vec::with_capacity(wantSz)
}

// PutByteBuffer is for returning byte buffers (see GetByteBuffer).
// Buffers smaller than minBufferSize or at least biggerBufMax are dropped.
pub fn PutByteBuffer(b: Vec<u8>) {
    if b.capacity() >= biggerBufMin && b.capacity() < biggerBufMax {
        internal32KByteBuffer.Put(b);
        return;
    }
    if b.capacity() >= minBufferSize && b.capacity() < biggerBufMin {
        internalByteBuffer.Put(b);
    }
}
