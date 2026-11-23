//! Process-state context `life`: HTTP server handle, signal channels, service freeze gate.
#![warn(unused_must_use)]
use crate::cmd::hub_ports::{LifecycleSysHandle, ReplicationStatsReports};
use crate::cmd::service::ServiceSignalCh;
use s3lite_bucket_types::bucket_meta_ports::{
    BucketEncryptionQueries, BucketMetadataStore, BucketObjectLockQueries, BucketPolicyQueries,
    BucketQuotaQueries, BucketVersioningQueries,
};
use s3lite_kernel::domain::kernel::miscutil::utc_now;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_state::Svc;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use crate::prelude::Error;
use std::time::SystemTime;
use std::sync::LazyLock;
use parking_lot::{Mutex as PLMutex, RwLock as PLRwLock};
use std::sync::atomic::{AtomicI32, AtomicU32};
use crate::internal::http as xhttp;
use s3lite_time::Timestamp;

s3lite_state::state_struct! {
    /// HTTP server handle, signal channels, service freeze gate.
    pub struct LifeState {
        /// Was `static globalHTTPServer`.
        pub http_server: Svc<xhttp::Server> = Svc::new();
        /// Was `static globalHTTPServerErrorCh`.
        pub http_server_error_ch: LazyLock<(tokio::sync::mpsc::UnboundedSender<Error>, tokio::sync::Mutex<tokio::sync::mpsc::UnboundedReceiver<Error>>)> = LazyLock::new(|| {
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    (tx, tokio::sync::Mutex::new(rx))
});
        /// Time when the server is started.
        /// Was `static globalBootTime`.
        pub boot_time: LazyLock<SystemTime> = LazyLock::new(|| SystemTime::from(utc_now()));
        /// `_S3LITE_DRIVE_ACTIVE_MONITORING`: probe drive writability in the background (read once from the environment).
        /// Was `static globalDriveMonitoring`.
        pub drive_monitoring: LazyLock<bool> = LazyLock::new(|| crate::pkg::env::get_value("_S3LITE_DRIVE_ACTIVE_MONITORING", crate::internal::config::ENABLE_ON) == crate::internal::config::ENABLE_ON);
        /// `_S3LITE_VEEAM_FORCE_SC` overrides the storage class returned by the backend if it is non-standard and a
        /// Veeam client is detected by its User Agent (read once from the environment).
        /// Was `static globalVeeamForceSC`.
        pub veeam_force_sc: LazyLock<String> = LazyLock::new(|| std::env::var("_S3LITE_VEEAM_FORCE_SC").unwrap_or_default());
        /// The release time of the running binary (written once by `common_main::init`, read by the update handlers).
        /// Was `static currentReleaseTime` of s3lite-api.
        pub current_release_time: LazyLock<PLRwLock<Timestamp>> = LazyLock::new(|| PLRwLock::new(Default::default()));
        /// 1 while a server update is being applied (the update handlers admit one at a time).
        /// Was `static updateInProgress` of s3lite-api.
        pub update_in_progress: AtomicU32 = AtomicU32::new(0);
        /// Was `static globalOSSignalCh`.
        pub os_signal_ch: LazyLock<(tokio::sync::mpsc::Sender<i32>, tokio::sync::Mutex<tokio::sync::mpsc::Receiver<i32>>)> = LazyLock::new(|| {
    let (tx, rx) = tokio::sync::mpsc::channel(1);
    (tx, tokio::sync::Mutex::new(rx))
});
        /// handles service freeze or un-freeze S3 API calls.
        /// Was `static globalServiceFreeze`.
        pub service_freeze: Svc<dyn std::any::Any + Send + Sync> = Svc::new();
        /// Only needed for tracking
        /// Was `static globalServiceFreezeCnt`.
        pub service_freeze_cnt: AtomicI32 = AtomicI32::new(0);
        /// Was `static globalServiceFreezeMu`.
        pub service_freeze_mu: PLMutex<()> = PLMutex::new(());
        /// Was `static globalServiceSignalCh`.
        pub service_signal_ch: LazyLock<ServiceSignalCh> = LazyLock::new(|| {
    let (tx, rx) = tokio::sync::mpsc::channel(1);
    ServiceSignalCh { tx, rx: tokio::sync::Mutex::new(rx) }
});
    }
}
