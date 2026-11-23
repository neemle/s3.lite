use crate::cmd::StorageAPI;
use s3lite_admin_types as admin_types;
use std::sync::Arc;
use crate::cmd::{
    FolderScanner,
    HealSequence, HealSource, ScannerService,
};
use s3lite_types::cmd::StorageError;
use crate::cmd::ScannerMetric::ScannerMetricCheckMissing;
use std::sync::atomic::{AtomicBool, Ordering};
use s3lite_ctx::Ctx;
use s3lite_metacache::cmd::{
    MetadataResolutionParams, list_path_raw,
};
use s3lite_kernel::domain::kernel::objnames::path2_bucket_object;
use s3lite_kernel::domain::kernel::color;
use s3lite_config::pkg::console;
use crate::data_scanner::folder_heal::FolderHeal;

/// Heals the folders and objects that the previous cycle knew and this one did not find.
pub(super) struct AbandonedHealer {
    pub(super) svc: ScannerService,
    pub(super) root: String,
    pub(super) verbose: bool,
    pub(super) quorum: i32,
    pub(super) log_prefix: String,
    pub(super) update_current_path: Arc<dyn Fn(&str) + Send + Sync>,
    pub(super) should_heal: Arc<dyn Fn() -> bool + Send + Sync>,
    pub(super) we_sleep: Arc<dyn Fn() -> bool + Send + Sync>,
    pub(super) sequence: Arc<HealSequence>,
    pub(super) resolver: Arc<parking_lot::Mutex<MetadataResolutionParams>>,
}

impl AbandonedHealer {
pub(super) fn new(scanner: &FolderScanner, sequence: Arc<HealSequence>) -> Self {
        // How to resolve results.
        let resolver = MetadataResolutionParams {
            dir_quorum: scanner.disks_quorum as i32,
            obj_quorum: scanner.disks_quorum as i32,
            bucket: String::new(),
            strict: false,
            ..Default::default()
        };
        Self {
            svc: scanner.svc,
            root: scanner.root.clone(),
            verbose: scanner.data_usage_scanner_debug,
            quorum: scanner.disks_quorum as i32,
            log_prefix: color::green("healObjects:"),
            update_current_path: scanner.update_current_path.clone(),
            should_heal: scanner.should_heal.clone(),
            we_sleep: scanner.we_sleep.clone(),
            sequence,
            resolver: Arc::new(parking_lot::Mutex::new(resolver)),
        }
    }

pub(super) fn debug(&self, message: std::fmt::Arguments<'_>) {
        if self.verbose {
            console::debugf(&message.to_string());
        }
    }

/// Lists the folder on the drives and heals what the drives disagree about. Returns whether an object was healed.
    pub(super) async fn heal_folder(self: &Arc<Self>, ctx: &Ctx, disks: &[Arc<dyn StorageAPI>], key: &str) -> bool {
        let (bucket, prefix) = path2_bucket_object(key);
        let stop_fn = self.svc.scanner.scanner_metrics.time(ScannerMetricCheckMissing);
        (self.update_current_path)(key);
        self.prepare_bucket(&bucket).await;
        let heal = FolderHeal { healer: self.clone(), bucket, ctx: ctx.child(), found: Arc::new(AtomicBool::new(false)) };
        let listed = list_path_raw(&heal.ctx, heal.options(disks, prefix)).await;
        heal.ctx.cancel();

        stop_fn();
        if let Err(error) = &listed
            && !s3lite_errkit::has(error, &StorageError::FileNotFound)
        {
            self.debug(format_args!("{} checking returned value {error} ({error:?})\n", self.log_prefix));
        }
        heal.found.load(Ordering::SeqCst)
    }

/// Bucket might be missing as well with abandoned children: make sure it is created first otherwise healing
    /// won't proceed for objects.
    async fn prepare_bucket(&self, bucket: &str) {
        if bucket != self.resolver.lock().bucket {
            // Go ignores the returned error here.
            let _ = self.sequence.queue_heal_task(HealSource { bucket: bucket.to_string(), ..Default::default() }, admin_types::HEAL_ITEM_BUCKET).await;
        }
        self.resolver.lock().bucket = bucket.to_string();
    }
}
