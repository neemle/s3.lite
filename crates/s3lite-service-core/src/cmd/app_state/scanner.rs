//! Process-state context `scanner`: Data scanner counters, metrics, sleepers, usage caches.
#![warn(unused_must_use)]
use crate::cmd::lowered::HEAL_OBJECT_SELECT_PROB;
use s3lite_kernel::domain::kernel::dynamic_sleeper::{DynamicSleeper, new_dynamic_sleeper};
use s3lite_metrics_types::ScannerMetrics;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use std::sync::LazyLock;
use std::sync::atomic::AtomicI32;
use std::sync::atomic::AtomicI64;
use crate::internal::cachevalue;

s3lite_state::state_struct! {
    /// Data scanner counters, metrics, sleepers, usage caches.
    pub struct ScannerState {
        /// An object is checked for healing once in this many cycles (the scan selects them by the hash of their folder); a test sets 1
        /// to have the scan check every object.
        pub heal_object_select: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(HEAL_OBJECT_SELECT_PROB);
        /// How often a namespace scan saves the data usage cache of a set while it runs, in nanoseconds; every scan adds up to a third
        /// of it as jitter so that the sets do not save together.
        pub cache_save_period: AtomicI64 = AtomicI64::new(30_000_000_000);
        /// uatomic.Duration -> AtomicI64 (nanoseconds)
        /// Was `static scannerCycle`.
        pub scanner_cycle: AtomicI64 = AtomicI64::new(60_000_000_000);
        /// Was `static scannerExcessFolders`.
        pub scanner_excess_folders: AtomicI64 = AtomicI64::new(50000);
        /// Was `static scannerExcessObjectVersions`.
        pub scanner_excess_object_versions: AtomicI64 = AtomicI64::new(100);
        /// Was `static scannerExcessObjectVersionsTotalSize`.
        pub scanner_excess_object_versions_total_size: AtomicI64 = AtomicI64::new(1024 * 1024 * 1024 * 1024);
        /// Was `static scannerIdleMode`.
        pub scanner_idle_mode: AtomicI32 = AtomicI32::new(0);
        /// Sleeper values are updated when config is loaded.
        /// Keep defaults same as config defaults
        /// Was `static scannerSleeper`.
        pub scanner_sleeper: std::sync::LazyLock<Arc<DynamicSleeper>> = std::sync::LazyLock::new(|| new_dynamic_sleeper(2.0, Duration::from_secs(1), true));
        /// Was `static globalScannerMetrics`.
        pub scanner_metrics: LazyLock<ScannerMetrics> = LazyLock::new(ScannerMetrics::default);
        /// Was `static prefixUsageCache`.
        pub prefix_usage_cache: std::sync::LazyLock<Arc<cachevalue::Cache<HashMap<String, u64>>>> = std::sync::LazyLock::new(cachevalue::new::<HashMap<String, u64>>);
        /// Maximum running concurrent saves on server.
        /// Was `static maxConcurrentScannerSaves`.
        pub max_concurrent_scanner_saves: std::sync::LazyLock<tokio::sync::Semaphore> = std::sync::LazyLock::new(|| tokio::sync::Semaphore::new(4));
        /// multipartScanSlots = make(chan struct{}, 2): a counting semaphore, acquired by sending and released by receiving.
        /// Was `static multipartScanSlots`.
        pub multipart_scan_slots: LazyLock<tokio::sync::Semaphore> = LazyLock::new(|| tokio::sync::Semaphore::new(2));
        /// dynamic sleeper to avoid thundering herd for trash folder expunge routine
        /// Was `static deleteCleanupSleeper`.
        pub delete_cleanup_sleeper: LazyLock<Arc<DynamicSleeper>> = LazyLock::new(|| new_dynamic_sleeper(5.0, Duration::from_millis(25), false));
        /// dynamic sleeper for multipart expiration routine
        /// Was `static deleteMultipartCleanupSleeper`.
        pub delete_multipart_cleanup_sleeper: LazyLock<Arc<DynamicSleeper>> = LazyLock::new(|| new_dynamic_sleeper(5.0, Duration::from_millis(25), false));
    }
}
