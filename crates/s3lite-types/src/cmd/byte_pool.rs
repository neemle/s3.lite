//! The byte buffer pool of the grid and of the storage format code (Go: `internal/grid` `GetByteBuffer`,
//! `GetByteBufferCap`, `PutByteBuffer`).
//!
//! The pool lives here, below the grid, because the type stems (`FileInfo` data buffers) use it and cannot name the grid
//! crate; the grid re-exports it under its Go names. A buffer pool is a legitimately process-wide object (AppState design,
//! section 7): it only recycles allocations and cannot change a result.
#![warn(unused_must_use)]
use crate::internal::bpool;
use std::sync::LazyLock;

// minBufferSize is the minimum buffer size.
// Buffers below this is not reused.
pub const MIN_BUFFER_SIZE: usize = 1 << 10;

// defaultBufferSize is the default buffer allocation size.
pub const DEFAULT_BUFFER_SIZE: usize = 4 << 10;

// maxBufferSize is the maximum buffer size.
// Buffers larger than this is not reused.
pub const MAX_BUFFER_SIZE: usize = 96 << 10;

// This is the assumed size of bigger buffers and allocation size.
pub const BIGGER_BUF_MIN: usize = 32 << 10;

// This is the maximum size of bigger buffers.
pub const BIGGER_BUF_MAX: usize = MAX_BUFFER_SIZE;

pub(crate) static INTERNAL_BYTE_BUFFER: LazyLock<bpool::Pool<Vec<u8>>> = LazyLock::new(|| {
    bpool::Pool {
        new: Some(Box::new(|| {
            let m: Vec<u8> = Vec::with_capacity(DEFAULT_BUFFER_SIZE);
            m
        })),
        ..Default::default()
    }
});

pub(crate) static INTERNAL32_K_BYTE_BUFFER: LazyLock<bpool::Pool<Vec<u8>>> = LazyLock::new(|| {
    bpool::Pool {
        new: Some(Box::new(|| {
            let m: Vec<u8> = Vec::with_capacity(BIGGER_BUF_MIN);
            m
        })),
        ..Default::default()
    }
});

// GetByteBuffer returns a length 0 byte buffer (there is no minimum size). The Go package-level func variable that
// could replace it is not used by any caller, so the function is the pool itself.
pub fn get_byte_buffer() -> Vec<u8> {
    let mut b = INTERNAL_BYTE_BUFFER.get_value();
    b.clear();
    b
}

// GetByteBufferCap returns a length 0 byte buffer with at least the given capacity.
pub fn get_byte_buffer_cap(want_sz: usize) -> Vec<u8> {
    if want_sz < DEFAULT_BUFFER_SIZE {
        let mut b = get_byte_buffer();
        b.clear();
        if b.capacity() >= want_sz {
            return b;
        }
        put_byte_buffer(b);
    }
    if want_sz <= MAX_BUFFER_SIZE {
        let mut b = INTERNAL32_K_BYTE_BUFFER.get_value();
        if b.capacity() >= want_sz {
            b.clear();
            return b;
        }
        INTERNAL32_K_BYTE_BUFFER.put(b);
    }
    Vec::with_capacity(want_sz)
}

// PutByteBuffer is for returning byte buffers (see GetByteBuffer).
// Buffers smaller than minBufferSize or at least biggerBufMax are dropped.
pub fn put_byte_buffer(bytes: Vec<u8>) {
    if bytes.capacity() >= BIGGER_BUF_MIN && bytes.capacity() < BIGGER_BUF_MAX {
        INTERNAL32_K_BYTE_BUFFER.put(bytes);
        return;
    }
    if bytes.capacity() >= MIN_BUFFER_SIZE && bytes.capacity() < BIGGER_BUF_MIN {
        INTERNAL_BYTE_BUFFER.put(bytes);
    }
}
