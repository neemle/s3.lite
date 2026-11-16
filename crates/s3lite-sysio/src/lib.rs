//! s3lite-sysio: OS primitives (disk info, file locks, mount info, process limits). Rank R0 (see
//! `arch/modules.toml` `[cargo.ranks]`): depends on no other s3lite crate, only on std, `libc` and a few
//! utility crates; every `cfg(unix)` / `cfg(windows)` branch of the former Go packages lives here.
//!
//! # Public contract
//!
//! A downstream crate may import exactly the modules below. The item names keep the Go spelling of the
//! ported packages (`GetInfo`, `LockedOpenFile`, ...), because the callers are still ports of Go code.
//! Fallible functions return `anyhow::Result`; there are no traits and no global state (apart from the
//! Windows-only mount-point cache).
//!
//! * [`disk`] (Go `internal/disk`)
//!   - [`disk::Info`] / [`disk::IOStats`]: plain serde structs (volume capacity, inodes, fs type, device
//!     numbers, rotational flag; per-drive IO counters).
//!   - [`disk::GetInfo`] `(path, first_time)` and [`disk::GetDriveStats`] `(major, minor)`; Linux reads
//!     statfs, `/proc/diskstats` and `/sys/block/*`, Windows reads `GetDiskFreeSpaceEx`. On Linux
//!     [`disk::readDriveStats`] / [`disk::readStat`] parse a sysfs `stat` file.
//!   - [`disk::SameDisk`] `(a, b)` and [`disk::IsRootDisk`] `(path, root)`: same-device test (always `false`
//!     on Windows).
//!   - O_DIRECT support: [`disk::ODirectPlatform`], [`disk::OpenFileDirectIO`], [`disk::DisableDirectIO`],
//!     [`disk::AlignedBlock`] and [`disk::AlignedBuf`] (a 4096-byte aligned heap block that derefs to
//!     `[u8]`).
//!   - [`disk::Fdatasync`] and [`disk::FadviseDontNeed`].
//! * [`lock`] (Go `internal/lock`): advisory `flock` wrappers. [`lock::LockedOpenFile`] (blocking),
//!   [`lock::TryLockedOpenFile`] (fails with [`lock::ErrAlreadyLocked`]), [`lock::RLockedOpenFile`] with the
//!   reference-counted [`lock::RLockedFile`], [`lock::LockedFile`] / [`lock::OsFile`], and [`lock::Open`]
//!   (plain open with raw libc flags).
//! * [`mountinfo`] (Go `internal/mountinfo`): [`mountinfo::CheckCrossDevice`] (refuses an export path with
//!   sub-mounts, reads `/proc/mounts`) and [`mountinfo::IsLikelyMountPoint`]. On unix the `/proc/mounts`
//!   parser items (`mountInfo`, `mountInfos`, `readProcMounts`, `parseMountFrom`, `checkCrossDevice`,
//!   `procMountsPath`) are public as in the Go package namespace, but only the two functions above are the
//!   contract.
//! * [`fsops`]: named file system operations whose exact semantics the disk layout relies on (`mkdir`, `mkdir_all`,
//!   `remove`, `remove_all`, `rename`, `open_file` with the [`fsops::oflag`] bits), snake_case, raw `io::Error`.
//! * [`fsmode`]: [`fsmode::FileMode`], a file's type and permission bits in the bit layout of Go's `os.FileMode`
//!   (a wire format: `StatInfo.Mode`, FTP/SFTP listings).
//! * [`sys`] (Go `pkg/sys`): [`sys::GetMaxOpenFileLimit`] / [`sys::SetMaxOpenFileLimit`],
//!   [`sys::GetMaxMemoryLimit`] / [`sys::SetMaxMemoryLimit`] (`(current, max)` pairs, `(0, 0)` and no-ops on
//!   Windows) and [`sys::GetMaxThreads`] (Linux only, an error elsewhere).
//!
//! Each module re-exports its per-platform files with a glob, which mimics the package-wide namespace of the
//! Go source; the glob is the contract, the per-file layout is not. Items that were private in the files stay
//! private; new helpers are at most `pub(super)` and only exist so the unit tests can reach them.
//!
//! The application crate `s3lite-services` keeps the old paths (`crate::internal::{disk, lock, mountinfo}`, `crate::pkg::sys`) with a
//! one-line `pub use s3lite_sysio::<module>;` facade each.
//!
//! # Platform coverage
//!
//! Only the Linux code runs in the CI container. Files for Windows, macOS, the BSDs, 32-bit Linux and s390x
//! cannot be compiled or run there; they are listed as exempt (with reasons) in `arch/coverage/s3lite-sysio.json`.

pub mod disk;
pub mod fsmode;
pub mod fsops;
pub mod lock;
pub mod mountinfo;
mod prelude;
pub mod sys;
#[cfg(test)]
mod tests;
