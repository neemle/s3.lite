//! vendor shim `bytebufferpool` (owner: G3) -- stand-in for github.com/valyala/bytebufferpool.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;
use once_cell::sync::Lazy;
use std::sync::Mutex;

// ByteBuffer provides byte buffer, which can be used for minimizing memory allocations.
#[derive(Debug, Default, Clone)]
pub struct ByteBuffer {
    // B is a byte buffer to use in append-like workloads.
    pub B: Vec<u8>,
}

impl ByteBuffer {
    // Len returns the size of the byte buffer.
    pub fn Len(&self) -> usize {
        self.B.len()
    }

    // ReadFrom implements io.ReaderFrom (std::io::Read source).
    pub fn ReadFrom(&mut self, r: &mut dyn std::io::Read) -> std::io::Result<i64> {
        let before = self.B.len();
        r.read_to_end(&mut self.B)?;
        Ok((self.B.len() - before) as i64)
    }

    // WriteTo implements io.WriterTo.
    pub fn WriteTo(&self, w: &mut dyn std::io::Write) -> std::io::Result<i64> {
        w.write_all(&self.B)?;
        Ok(self.B.len() as i64)
    }

    // Bytes returns b.B, i.e. all the bytes accumulated in the buffer.
    pub fn Bytes(&self) -> &[u8] {
        &self.B
    }

    // Write implements io.Writer - it appends p to ByteBuffer.B
    pub fn Write(&mut self, p: &[u8]) -> Result<usize> {
        self.B.extend_from_slice(p);
        Ok(p.len())
    }

    // WriteByte appends the byte c to the buffer.
    pub fn WriteByte(&mut self, c: u8) -> Result<()> {
        self.B.push(c);
        Ok(())
    }

    // WriteString appends s to ByteBuffer.B.
    pub fn WriteString(&mut self, s: &str) -> Result<usize> {
        self.B.extend_from_slice(s.as_bytes());
        Ok(s.len())
    }

    // Set sets ByteBuffer.B to p.
    pub fn Set(&mut self, p: &[u8]) {
        self.B.clear();
        self.B.extend_from_slice(p);
    }

    // SetString sets ByteBuffer.B to s.
    pub fn SetString(&mut self, s: &str) {
        self.Set(s.as_bytes());
    }

    // String returns string representation of ByteBuffer.B.
    pub fn String(&self) -> String {
        String::from_utf8_lossy(&self.B).into_owned()
    }

    // Reset makes ByteBuffer.B empty.
    pub fn Reset(&mut self) {
        self.B.clear();
    }
}

impl std::io::Write for ByteBuffer {
    fn write(&mut self, p: &[u8]) -> std::io::Result<usize> {
        self.B.extend_from_slice(p);
        Ok(p.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[async_trait::async_trait]
impl crate::vendor::io::Writer for ByteBuffer {
    async fn Write(&mut self, p: &[u8]) -> Result<usize> {
        self.B.extend_from_slice(p);
        Ok(p.len())
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

// Pool represents byte buffer pool.
#[derive(Default)]
pub struct Pool {
    pool: Mutex<Vec<ByteBuffer>>,
}

impl Pool {
    pub fn new() -> Pool {
        Pool { pool: Mutex::new(Vec::new()) }
    }

    // Get returns new byte buffer with zero length.
    pub fn Get(&self) -> ByteBuffer {
        self.pool.lock().unwrap().pop().unwrap_or_default()
    }

    // Put releases byte buffer obtained via Get to the pool.
    pub fn Put(&self, mut b: ByteBuffer) {
        b.Reset();
        let mut p = self.pool.lock().unwrap();
        if p.len() < 1024 {
            p.push(b);
        }
    }
}

// defaultPool is the pool behind the package level Get/Put.
pub static defaultPool: Lazy<Pool> = Lazy::new(Pool::new);

// Get returns an empty byte buffer from the pool.
pub fn Get() -> ByteBuffer {
    defaultPool.Get()
}

// Put returns byte buffer to the pool.
pub fn Put(b: ByteBuffer) {
    defaultPool.Put(b)
}
