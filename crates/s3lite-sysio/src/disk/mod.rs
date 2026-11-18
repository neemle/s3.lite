//! Disks: capacity of a volume, drive I/O counters, aligned buffers and O_DIRECT access.
mod aligned;
mod direct_io;
mod io_stats;
mod space;

pub use aligned::AlignedBuf;
pub use direct_io::{disable_direct_io, fdatasync, open_file_direct_io};
pub use io_stats::{get_drive_stats, IOStats};
pub use space::{get_info, is_root_disk, Info};

/// A zeroed buffer of `block_size` bytes that is valid for O_DIRECT I/O.
pub fn aligned_block(block_size: usize) -> AlignedBuf {
    AlignedBuf::new(block_size)
}
