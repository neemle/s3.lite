//! AppState context `scanner`: Data scanner counters, metrics, sleepers, usage caches.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::super::*;
use crate::prelude::*;
use once_cell::sync::Lazy;
use std::sync::atomic::AtomicI32;
use std::sync::atomic::AtomicI64;
use crate::internal::config;
use crate::internal::cachevalue;

s3lite_state::state_struct! {
    /// Data scanner counters, metrics, sleepers, usage caches.
    pub struct ScannerState {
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
        pub scanner_sleeper: once_cell::sync::Lazy<Arc<dynamicSleeper>> = once_cell::sync::Lazy::new(|| newDynamicSleeper(2.0, Duration::from_secs(1), true));
        /// Was `static globalScannerMetrics`.
        pub scanner_metrics: Lazy<scannerMetrics> = Lazy::new(|| scannerMetrics::default());
        /// Was `static prefixUsageCache`.
        pub prefix_usage_cache: once_cell::sync::Lazy<Arc<cachevalue::Cache<HashMap<String, u64>>>> = once_cell::sync::Lazy::new(|| cachevalue::New::<HashMap<String, u64>>());
        /// Maximum running concurrent saves on server.
        /// Was `static maxConcurrentScannerSaves`.
        pub max_concurrent_scanner_saves: once_cell::sync::Lazy<tokio::sync::Semaphore> = once_cell::sync::Lazy::new(|| tokio::sync::Semaphore::new(4));
        /// multipartScanSlots = make(chan struct{}, 2): a counting semaphore, acquired by sending and released by receiving.
        /// Was `static multipartScanSlots`.
        pub multipart_scan_slots: Lazy<tokio::sync::Semaphore> = Lazy::new(|| tokio::sync::Semaphore::new(2));
        /// dynamic sleeper to avoid thundering herd for trash folder expunge routine
        /// Was `static deleteCleanupSleeper`.
        pub delete_cleanup_sleeper: Lazy<Arc<dynamicSleeper>> = Lazy::new(|| newDynamicSleeper(5.0, Duration::from_millis(25), false));
        /// dynamic sleeper for multipart expiration routine
        /// Was `static deleteMultipartCleanupSleeper`.
        pub delete_multipart_cleanup_sleeper: Lazy<Arc<dynamicSleeper>> = Lazy::new(|| newDynamicSleeper(5.0, Duration::from_millis(25), false));
    }
}
