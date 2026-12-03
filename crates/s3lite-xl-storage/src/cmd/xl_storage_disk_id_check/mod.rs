//! PORT OF go-src/cmd/xl-storage-disk-id-check.go (1155 lines)

#![warn(unused_must_use)]

/// Declares the calls of the drive that are counted and timed: the enum and the table of their names (the variant name
/// is the name shown in the metrics and the traces), so that a metric and its name cannot drift apart.
macro_rules! storage_metrics {
    ($($variant:ident),+ $(,)?) => {
        #[derive(Clone, Copy, Debug)]
        pub(crate) enum StorageMetric { $($variant),+ }

        /// The names of the metrics, in the order of [`StorageMetric`].
        pub(crate) const STORAGE_METRIC_NAMES: &[&str] = &[$(stringify!($variant)),+];
    };
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod api_tests;

mod storage_metric_impls;
mod done_func;
mod disk_health;
mod xl_storage_disk_id_check;
mod xl_storage_disk_id_check_storage_api;
mod xl_storage_disk_id_check_count_check;
mod xl_storage_disk_id_check_monitor_probe;
mod constants;
mod locked_last_minute_latency;
mod health_disk_ctx_value;
mod disk_health_tracker;
mod tracked_call;
mod finished_call;
mod rename_move_paths;
mod async_read_to_read;
mod read_to_async_read;
mod health_reader;
mod health_writer;

pub(crate) use done_func::DoneFunc;
pub use disk_health::{disk_health_check_ok, new_xl_storage_disk_id_check};
pub(crate) use disk_health::{disk_health_reader, disk_health_writer};
pub use xl_storage_disk_id_check::XlStorageDiskIDCheck;
pub(crate) use constants::STORAGE_METRIC_COUNT;
pub use locked_last_minute_latency::LockedLastMinuteLatency;
pub(crate) use health_disk_ctx_value::HealthDiskCtxValue;
pub(crate) use disk_health_tracker::DiskHealthTracker;
pub(crate) use tracked_call::TrackedCall;
pub(crate) use async_read_to_read::AsyncReadToRead;
pub(crate) use read_to_async_read::ReadToAsyncRead;



storage_metrics!(
    MakeVolBulk, MakeVol, ListVols, StatVol, DeleteVol, WalkDir, ListDir, ReadFile, AppendFile, CreateFile,
    ReadFileStream, RenameFile, RenameData, CheckParts, Delete, DeleteVersions, VerifyFile, WriteAll, DeleteVersion,
    WriteMetadata, UpdateMetadata, ReadVersion, ReadXL, ReadAll, StatInfoFile, DeleteAbandonedParts, DiskInfo,
    DeleteBulk, RenamePart, ReadParts,
);
