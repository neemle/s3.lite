//! PORT OF go-src/internal/disk/disk.go (62 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// Info stat fs struct is container which holds following values
// Total - total size of the volume / disk
// Free - free size of the volume / disk
// Files - total inodes available
// Ffree - free inodes available
// FSType - file system type
// Major - major dev id
// Minor - minor dev id
// Devname - device name
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Info {
    pub Total: u64,
    pub Free: u64,
    pub Used: u64,
    pub Files: u64,
    pub Ffree: u64,
    pub FSType: String,
    pub Major: u32,
    pub Minor: u32,
    pub Name: String,
    pub Rotational: Option<bool>,
    pub NRRequests: u64,
}

// IOStats contains stats of a single drive
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct IOStats {
    pub ReadIOs: u64,
    pub ReadMerges: u64,
    pub ReadSectors: u64,
    pub ReadTicks: u64,
    pub WriteIOs: u64,
    pub WriteMerges: u64,
    pub WriteSectors: u64,
    pub WriteTicks: u64,
    pub CurrentIOs: u64,
    pub TotalTicks: u64,
    pub ReqTicks: u64,
    pub DiscardIOs: u64,
    pub DiscardMerges: u64,
    pub DiscardSectors: u64,
    pub DiscardTicks: u64,
    pub FlushIOs: u64,
    pub FlushTicks: u64,
}

// AlignedBuf - a heap block whose start address is aligned to the O_DIRECT block size (4096, directio.AlignSize),
// the result of Go's directio.AlignedBlock. A Vec<u8> cannot carry an allocation alignment, so the O_DIRECT
// buffers (pools, the write-check block) are this type; it derefs to the byte slice.
pub struct AlignedBuf {
    ptr: std::ptr::NonNull<u8>,
    len: usize,
}

const alignedBufAlign: usize = 4096;

unsafe impl Send for AlignedBuf {}
unsafe impl Sync for AlignedBuf {}

impl AlignedBuf {
    // new returns a zeroed block of len bytes.
    pub fn new(len: usize) -> AlignedBuf {
        if len == 0 {
            // Dangling but aligned, nothing is allocated.
            return AlignedBuf { ptr: std::ptr::NonNull::new(alignedBufAlign as *mut u8).unwrap(), len: 0 };
        }
        let layout = std::alloc::Layout::from_size_align(len, alignedBufAlign).expect("aligned block layout");
        let p = unsafe { std::alloc::alloc_zeroed(layout) };
        match std::ptr::NonNull::new(p) {
            Some(ptr) => AlignedBuf { ptr, len },
            None => std::alloc::handle_alloc_error(layout),
        }
    }
}

impl Default for AlignedBuf {
    fn default() -> Self {
        AlignedBuf::new(0)
    }
}

impl Clone for AlignedBuf {
    fn clone(&self) -> Self {
        let mut b = AlignedBuf::new(self.len);
        b.copy_from_slice(self);
        b
    }
}

impl Drop for AlignedBuf {
    fn drop(&mut self) {
        if self.len > 0 {
            unsafe { std::alloc::dealloc(self.ptr.as_ptr(), std::alloc::Layout::from_size_align_unchecked(self.len, alignedBufAlign)) };
        }
    }
}

impl std::ops::Deref for AlignedBuf {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        unsafe { std::slice::from_raw_parts(self.ptr.as_ptr(), self.len) }
    }
}

impl std::ops::DerefMut for AlignedBuf {
    fn deref_mut(&mut self) -> &mut [u8] {
        unsafe { std::slice::from_raw_parts_mut(self.ptr.as_ptr(), self.len) }
    }
}

impl std::fmt::Debug for AlignedBuf {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "AlignedBuf({} bytes)", self.len)
    }
}
