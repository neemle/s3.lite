//! s3lite-sysio: OS primitives (disk info, file system operations, mount table, process limits). Rank R0 (see
//! `arch/modules.toml` `[cargo.ranks]`): depends on no other s3lite crate, only on std, `libc` and `anyhow`. Linux is
//! the only supported platform: there are no per-OS fallbacks.
//!
//! # Public contract
//!
//! A downstream crate may import exactly the modules below. Fallible functions return `anyhow::Result` (the I/O ones of
//! [`fsops`] the raw `io::Error`); there are no traits and no global state.
//!
//! * [`disk`]
//!   - [`disk::get_info`] `(path)`: [`disk::Info`] of the volume that holds a path (statfs: capacity, inodes, file system
//!     type name, device numbers); [`disk::is_root_disk`] `(path, root)`: same-device test.
//!   - [`disk::get_drive_stats`] `(major, minor)`: [`disk::IOStats`], the counters of `/sys/dev/block/<major>:<minor>/stat`.
//!   - O_DIRECT support: [`disk::open_file_direct_io`], [`disk::disable_direct_io`], [`disk::aligned_block`] and
//!     [`disk::AlignedBuf`] (a 4096-byte aligned heap block that derefs to `[u8]`).
//!   - [`disk::fdatasync`].
//! * [`mountinfo`]: [`mountinfo::check_cross_device`] refuses an export path that has sub-mounts in `/proc/mounts`.
//! * [`fsops`]: named file system operations whose exact semantics the disk layout relies on (`mkdir`, `remove`,
//!   `remove_all`, `open_file` with the [`fsops::oflag`] bits, `close`, `read_at`), raw `io::Error`.
//! * [`fsmode`]: [`fsmode::FileMode`], a file's type and permission bits in the bit layout of Go's `os.FileMode`
//!   (a wire format: `StatInfo.Mode`).
//! * [`sys`]: [`sys::get_max_open_file_limit`] / [`sys::set_max_open_file_limit`] (`(soft, hard)` pairs),
//!   [`sys::get_max_memory_limit`] and [`sys::get_max_threads`].
//!
//! The application crates keep their old paths (`crate::internal::{disk, mountinfo}`, `crate::pkg::sys`) with a one-line
//! `pub use s3lite_sysio::<module>;` facade each.

pub mod disk;
pub mod fsmode;
pub mod fsops;
pub mod mountinfo;
pub mod sys;

#[cfg(test)]
mod tests;
