//! PORT OF go-src/internal/disk/disk.go (62 lines)
#![warn(unused_must_use)]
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
    #[serde(rename = "Total")]
    pub total: u64,
    #[serde(rename = "Free")]
    pub free: u64,
    #[serde(rename = "Used")]
    pub used: u64,
    #[serde(rename = "Files")]
    pub files: u64,
    #[serde(rename = "Ffree")]
    pub ffree: u64,
    #[serde(rename = "FSType")]
    pub fs_type: String,
    #[serde(rename = "Major")]
    pub major: u32,
    #[serde(rename = "Minor")]
    pub minor: u32,
    #[serde(rename = "Name")]
    pub name: String,
    #[serde(rename = "Rotational")]
    pub rotational: Option<bool>,
    #[serde(rename = "NRRequests")]
    pub nr_requests: u64,
}

// IOStats contains stats of a single drive
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct IOStats {
    #[serde(rename = "ReadIOs")]
    pub read_i_os: u64,
    #[serde(rename = "ReadMerges")]
    pub read_merges: u64,
    #[serde(rename = "ReadSectors")]
    pub read_sectors: u64,
    #[serde(rename = "ReadTicks")]
    pub read_ticks: u64,
    #[serde(rename = "WriteIOs")]
    pub write_i_os: u64,
    #[serde(rename = "WriteMerges")]
    pub write_merges: u64,
    #[serde(rename = "WriteSectors")]
    pub write_sectors: u64,
    #[serde(rename = "WriteTicks")]
    pub write_ticks: u64,
    #[serde(rename = "CurrentIOs")]
    pub current_i_os: u64,
    #[serde(rename = "TotalTicks")]
    pub total_ticks: u64,
    #[serde(rename = "ReqTicks")]
    pub req_ticks: u64,
    #[serde(rename = "DiscardIOs")]
    pub discard_i_os: u64,
    #[serde(rename = "DiscardMerges")]
    pub discard_merges: u64,
    #[serde(rename = "DiscardSectors")]
    pub discard_sectors: u64,
    #[serde(rename = "DiscardTicks")]
    pub discard_ticks: u64,
    #[serde(rename = "FlushIOs")]
    pub flush_i_os: u64,
    #[serde(rename = "FlushTicks")]
    pub flush_ticks: u64,
}

// AlignedBuf - a heap block whose start address is aligned to the O_DIRECT block size (4096, directio.AlignSize),
// the result of Go's directio.AlignedBlock. A Vec<u8> cannot carry an allocation alignment, so the O_DIRECT
// buffers (pools, the write-check block) are this type; it derefs to the byte slice.
pub struct AlignedBuf {
    ptr: std::ptr::NonNull<u8>,
    len: usize,
}

const ALIGNED_BUF_ALIGN: usize = 4096;

unsafe impl Send for AlignedBuf {}
unsafe impl Sync for AlignedBuf {}

impl AlignedBuf {
    // new returns a zeroed block of len bytes.
    pub fn new(len: usize) -> AlignedBuf {
        if len == 0 {
            // Dangling but aligned, nothing is allocated.
            return AlignedBuf { ptr: std::ptr::NonNull::new(ALIGNED_BUF_ALIGN as *mut u8).unwrap(), len: 0 };
        }
        let layout = std::alloc::Layout::from_size_align(len, ALIGNED_BUF_ALIGN).expect("aligned block layout");
        let pointer = unsafe { std::alloc::alloc_zeroed(layout) };
        match std::ptr::NonNull::new(pointer) {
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
        let mut buffer = AlignedBuf::new(self.len);
        buffer.copy_from_slice(self);
        buffer
    }
}

impl Drop for AlignedBuf {
    fn drop(&mut self) {
        if self.len > 0 {
            unsafe { std::alloc::dealloc(self.ptr.as_ptr(), std::alloc::Layout::from_size_align_unchecked(self.len, ALIGNED_BUF_ALIGN)) };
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
