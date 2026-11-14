//! vendor shim `crc32` (owner: G1) -- Go's `hash/crc32` (table driven, reflected polynomials).
//! (Fast paths elsewhere use the `crc32fast` / `crc32c` crates; this keeps the Go API for 1:1 ports.)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;
use std::sync::LazyLock;

/// The size of a CRC-32 checksum in bytes.
pub const Size: usize = 4;

/// Predefined polynomials.
pub const IEEE: u32 = 0xedb88320;
pub const Castagnoli: u32 = 0x82f63b78;
pub const Koopman: u32 = 0xeb31d82e;

/// crc32.Table
#[derive(Clone)]
pub struct Table(pub Box<[u32; 256]>);

/// crc32.MakeTable
pub fn MakeTable(poly: u32) -> Table {
    let mut t = Box::new([0u32; 256]);
    for i in 0..256u32 {
        let mut crc = i;
        for _ in 0..8 {
            if crc & 1 == 1 {
                crc = (crc >> 1) ^ poly;
            } else {
                crc >>= 1;
            }
        }
        t[i as usize] = crc;
    }
    Table(t)
}

/// crc32.IEEETable
pub static IEEETable: LazyLock<Table> = LazyLock::new(|| MakeTable(IEEE));

/// crc32.Update
pub fn Update(crc: u32, tab: &Table, p: &[u8]) -> u32 {
    let mut crc = !crc;
    for &v in p {
        crc = tab.0[((crc as u8) ^ v) as usize] ^ (crc >> 8);
    }
    !crc
}

/// crc32.Checksum
pub fn Checksum(data: &[u8], tab: &Table) -> u32 {
    Update(0, tab, data)
}

/// crc32.ChecksumIEEE
pub fn ChecksumIEEE(data: &[u8]) -> u32 {
    crc32fast::hash(data)
}

/// The hash.Hash32 returned by `New` / `NewIEEE`.
#[derive(Clone)]
pub struct digest {
    pub crc: u32,
    pub tab: Table,
}

/// crc32.New
pub fn New(tab: &Table) -> digest {
    digest { crc: 0, tab: tab.clone() }
}

/// crc32.NewIEEE
pub fn NewIEEE() -> digest {
    New(&IEEETable)
}

impl digest {
    pub fn Size(&self) -> usize {
        Size
    }
    pub fn BlockSize(&self) -> usize {
        1
    }
    pub fn Reset(&mut self) {
        self.crc = 0;
    }
    pub fn Write(&mut self, p: &[u8]) -> Result<usize> {
        self.crc = Update(self.crc, &self.tab, p);
        Ok(p.len())
    }
    pub fn Sum32(&self) -> u32 {
        self.crc
    }
    /// Sum appends the big-endian checksum to b.
    pub fn Sum(&self, b: &[u8]) -> Vec<u8> {
        let mut out = b.to_vec();
        out.extend_from_slice(&self.crc.to_be_bytes());
        out
    }
}

impl std::io::Write for digest {
    fn write(&mut self, p: &[u8]) -> std::io::Result<usize> {
        self.crc = Update(self.crc, &self.tab, p);
        Ok(p.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
