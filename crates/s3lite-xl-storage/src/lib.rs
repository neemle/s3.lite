//! s3lite-xl-storage (rank R6): the local-drive adapter of the `StorageAPI` port. It turns one mounted directory (a
//! "drive") into the storage the erasure layer talks to: volumes (buckets), objects as `xl.meta` plus part files, the
//! `format.json` identity of the drive and the system volumes below `.minio.sys`. It depends only on lower ranks
//! (`s3lite-types`, `s3lite-ports` and the R0..R5 crates) and holds no process-wide state: what it reads from the server
//! (config values, trace bus, OS counters) comes from the [`host::XlStorageHost`] it is opened with.
//!
//! # Contract tier
//! Tier 1 for everything that reaches the disk: the `xl.meta` v1/v2 byte layout, the object directory layout
//! (`<volume>/<object>/xl.meta`, `<object>/<dataDir uuid>/part.N`), `format.json`, the system volumes
//! (`.minio.sys/{tmp,tmp/.trash,multipart,config,buckets}`) and the bitrot-protected part files. The golden tests of
//! the root crate (`golden_xlmeta`, `golden_sys_meta`, `golden_legacy`, `golden_manual`, `legacy_volume`) read
//! volumes written by the Go server through this crate and must stay green. The Rust API is tier 2: it keeps the Go
//! shape (`&Ctx` first, `anyhow::Result`, Go method spelling).
//!
//! # Public contract
//! * [`cmd::newXLStorage`] opens a drive on a [`host::XlStorageHost`]: it validates the path and probes the filesystem (xattr and O_DIRECT
//!   support, root-disk guard), optionally clears the temporary area, reads `format.json` when there is one (learning
//!   the drive's own disk ID and its position in the set layout) and creates the system volumes. It returns the bare
//!   [`cmd::xlStorage`].
//! * [`cmd::newXLStorageDiskIDCheck`] wraps it into [`cmd::xlStorageDiskIDCheck`], **the** implementation of
//!   `s3lite_ports::ports::storage::StorageAPI` for local drives. Every call first compares the disk ID the wrapper
//!   remembers (`SetDiskID`) with the one `format.json` holds and fails with `DiskNotFound` when the drive was
//!   replaced (an empty remembered ID lets calls through: the server may be about to write the format); `WalkDir`
//!   also checks the ID the caller sent. The wrapper keeps per-call latency and error counters (`DiskMetrics`), runs
//!   the call on a worker with the deadline of [`host::XlStorageHost::drive_max_timeout`] (a hung disk call is
//!   abandoned, not awaited), refuses calls with `FaultyDisk` after repeated timeouts and, with active monitoring on,
//!   probes the drive in the background until it answers again.
//! * [`cmd::xlStorage`] has the same operations as inherent methods: volumes (`MakeVol`, `MakeVolBulk`, `ListVols`,
//!   `StatVol`, `DeleteVol`), versions (`WriteMetadata`, `UpdateMetadata`, `ReadVersion`, `ReadXL`,
//!   `DeleteVersion(s)`, `RenameData`), files (`CreateFile`, `ReadFile`, `ReadFileStream`, `AppendFile`, `WriteAll`,
//!   `ReadAll`, `RenameFile`, `RenamePart`, `Delete`, `DeleteBulk`, `ListDir`, `StatInfoFile`), checks (`CheckParts`,
//!   `VerifyFile`, `ReadParts`, `CleanAbandonedData`) and `DiskInfo`. Callers outside the crate go through the
//!   wrapper.
//! * The OS helpers ([`cmd::os_reliable`], [`cmd::os_instrumented`], [`cmd::os_unix`]): `mkdirAll`, `renameAll`,
//!   `removeAll`, `readDirFn`, `readDirN`, `Access`, `Lstat`, `Rename`, ... with the Go error mapping
//!   (`osErrToFileErr`) and the per-call OS metrics and trace events (the counters and the bus of the host, `updateOSMetrics`);
//!   the wrappers that touch the OS take the host as their first argument.
//!
//! # Host (what the drive reads from the server)
//! Statics do not move into the crate. [`host::XlStorageHost`] lists exactly what the drive needs; the composition
//! code passes the real implementation to [`cmd::newXLStorage`] (services: `RootXlStorageHost`) and the drive keeps it.
//! [`host::DefaultXlStorageHost`] answers with the value the static has before the server starts, so the crate works
//! as a library and in its own tests.
//!
//! | group | methods |
//! |---|---|
//! | config values | `drive_max_timeout`, `inline_block`, `odirect_enabled`, `root_disk_threshold` |
//! | config values | `drive_active_monitoring`, `scanner_should_sleep` |
//! | mode switches | `is_testing`, `is_cicd`, `is_erasure_sd`, `fs_osync` |
//! | sinks and pools | `local_node_name`, `trace`, `os_metrics`, `get_byte_buffer` |
//! | engine hooks | `ns_scanner`, `walk_dir`, `format_migrate`, `cleanup_tmp` |
//!
//! The Go sources of the values are `globalDriveConfig`, `globalStorageClass`, `globalAPIConfig`,
//! `globalRootDiskThreshold`, `globalDriveMonitoring` and `scannerIdleMode` (config), `globalIsTesting`,
//! `globalIsCICD`, `globalIsErasureSD` and `globalFSOSync` (switches), `globalLocalNodeName`, `globalTrace` and the
//! grid byte-buffer pool (sinks); the hooks stand for the data scanner, the metacache walker, `formatErasureMigrate`
//! and `bgFormatErasureCleanupTmp`.
//!
//! The engine hooks invert the dependency on work the erasure layer or the application services own (the drive cannot
//! depend on them: they sit at its rank or above). `xlStorage::NSScanner` and `xlStorage::WalkDir` keep their
//! signatures and forward to the hook (the scan count behind `DiskInfo::Scanning` stays here); `newXLStorage` calls
//! `format_migrate` and `cleanup_tmp`. The process-wide logger context is
//! `s3lite_kernel::domain::kernel::global_context::GlobalContext`.
//!
//! # On-disk behaviour the crate guarantees
//! * Metadata writes of the version operations (`xl.meta`) go through a file under `.minio.sys/tmp` that is renamed
//!   into place, and a failed write removes the temporary file. `WriteAll` writes the target in place (and truncates
//!   it when the write fails half way, so a partial file is never mistaken for a complete one).
//! * `CreateFile` creates the part file exclusively (it never overwrites) and part files are verified against their
//!   bitrot sums on `ReadFile` (with a `BitrotVerifier`), `VerifyFile` and `CheckParts`.
//! * Volume names with `.` / `..` / traversal components are rejected (`VolumeNotFound`), too long paths are rejected
//!   (`FileNameTooLong`; macOS limit 1016 bytes, windows 1024).
//! * Deleting a version of an object that has other versions rewrites its `xl.meta`; deleting the last one removes
//!   the object directory (moved to `.minio.sys/tmp/.trash` and purged in the background).
//! * `format.json`: the disk ID (`xl.this`) is read on open and re-read when the file changes; a drive whose position
//!   in the set layout differs from its endpoint is refused (`InconsistentDisk`); `xl.distributionAlgo == "CRCMOD"`
//!   marks a legacy layout (legacy metadata files are renamed on first write).
//! * `DiskInfo` is cached for one second; total / free / used come from the filesystem, `Scanning` is true while a
//!   scan of this drive runs.
//!
//! # Platform notes
//! The crate compiles on unix and windows. `os_unix` / `os_windows`, `is_dir_empty_linux` / `_other`,
//! `os_rename_linux` / `_nolinux`, `os_dirent_*` and `xl_storage_noatime_{supported,notsupported}` keep the `cfg`
//! gates of the Go build tags (`os_other` stays uncompiled). O_NOATIME and O_DSYNC are used where the platform has
//! them (unix without macOS and FreeBSD); O_DIRECT is probed per filesystem and only used when the process enables
//! it. Windows is compile-only: the contract tests run on linux in the dev container.
//!
//! # Panics
//! No call panics on bad input from the caller or from the disk: every failure is a `StorageError` or the OS error
//! mapped by `osErrToFileErr`. A panic inside a deadline worker is contained by the supervisor of `s3lite-rt` and
//! becomes an error of that call. A panicking engine hook unwinds to the caller of `NSScanner` / `WalkDir`; the scan
//! count stays balanced (guard). `newXLStorage` on a path that is not a usable drive is an error, never a panic.
//!
//! # Back references
//! None to the root crate. Every name the stems used from other `cmd` stems comes from the lower crates through the
//! private `use` lines of [`cmd`] (technique E3 of the split plan) or from the crate-private `support` module. Two
//! small copies exist on purpose because the original belongs to the erasure layer, which sits at the same rank:
//! `diskFormat` (reads `xl.this`, `xl.sets` and `xl.distributionAlgo` of `format.json`; the full `formatErasureV3`
//! and its migration stay in the root crate) and the `erase_writer_lifetime` helper of `WalkDir` (the remote drive of
//! the root crate has the same lines).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
pub mod prelude;
pub mod host;
pub mod cmd;
pub(crate) mod support;
pub(crate) mod format_identity;

// Go-io adapter macros live in the gostd crate; the moved stems keep their `crate::impl_io_*!` paths.

// Layered seam (technique E1 of the split plan): the moved stems keep their `crate::vendor::..`, `crate::internal::..`,
// `crate::madmin` paths; these private re-exports resolve them to the lower crates.
pub(crate) use s3lite_gostd::vendor;
pub(crate) use s3lite_madmin as madmin;
pub(crate) mod internal {
    pub use s3lite_bucket_rules::internal::bucket;
    pub use s3lite_config::internal::config;
    pub use s3lite_crypto::internal::crypto;
    pub use s3lite_hash::internal::hash;
    pub use s3lite_http::internal::http;
    pub use s3lite_kernel::domain::kernel::bpool;
    pub use s3lite_kernel::domain::kernel::cachevalue;
    pub use s3lite_kernel::internal::ioutil;
    pub use s3lite_logger::internal::logger;
    pub use s3lite_sysio::disk;
    pub use s3lite_sysio::mountinfo;
}
pub(crate) mod pkg {
    pub use s3lite_kernel::domain::kernel::{ellipses, net, set, wildcard};
    pub use s3lite_kernel::pkg::env;
}
pub(crate) use s3lite_kernel::domain;
