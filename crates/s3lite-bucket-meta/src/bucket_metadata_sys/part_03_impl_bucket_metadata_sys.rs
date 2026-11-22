use s3lite_service_core::cmd::AppState;
use std::sync::Arc;
use s3lite_service_core::cmd::BucketLoads;
use s3lite_service_core::cmd::BucketMetadataSys;
use s3lite_service_core::cmd::BucketMetadataSysData;
use s3lite_types::cmd::BucketOptions;
use std::time::Duration;
use s3lite_service_core::cmd::DynamicSleeper;
use s3lite_types::domain::types::PeerError;
use anyhow::Result;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use anyhow::anyhow;
use s3lite_service_core::cmd::internal_log_if;
use s3lite_service_core::cmd::internal_log_once_if;
use s3lite_service_core::cmd::new_dynamic_sleeper;
use s3lite_rt::supervisor::spawn_supervised;
use parking_lot::RwLock as RWMutex;
use rand::RngExt;
use s3lite_ctx::Ctx;
use s3lite_admin_types as admin_types;
use s3lite_s3client::pkg::set;
use crate::internal::logger;

impl BucketMetadataSys {
    // loadShared loads the metadata of a bucket for the callers that wait on one load (the error is shared with them).
    async fn load_shared(&self, ctx: &Ctx, obj_api: &Arc<dyn ObjectLayer>, bucket: &str) -> (BucketMetadata, Option<s3lite_errkit::Shared>) {
        match load_bucket_metadata(self.app, ctx, obj_api, bucket).await {
            Ok(metadata) => (metadata, None),
            Err(error) => {
                // bucket metadata not yet initialized
                let error = if self.initialized() { error } else { BucketMetadataError::BucketMetadataNotInitialized.into() };
                (new_bucket_metadata(bucket), Some(s3lite_errkit::Shared::new(error)))
            }
        }
    }

    // GetConfig returns a specific configuration from the bucket metadata.
    // The returned object may not be modified.
    // reloaded will be true if metadata refreshed from disk
    pub async fn get_config(&self, ctx: &Ctx, bucket: &str) -> (BucketMetadata, bool, Result<()>) {
        let obj_api = match self.object_layer_for(bucket) {
            Ok(obj_api) => obj_api,
            Err(error) => return (new_bucket_metadata(bucket), false, Err(error)),
        };

        if let Some(metadata) = self.rw_mutex.read().metadata_map.get(bucket) {
            return (metadata.clone(), false, Ok(()));
        }

        let ((metadata, load_error), _) = self.group.work(bucket, || self.load_shared(ctx, &obj_api, bucket)).await;
        let mut sys = self.rw_mutex.write();
        // A writer may have published a newer configuration while the disk read
        // was in flight. Never replace that publication with the older load.
        if let Some(current) = sys.metadata_map.get(bucket) {
            return (current.clone(), false, Ok(()));
        }
        if let Some(error) = load_error {
            return (metadata, false, Err(error.error()));
        }
        sys.metadata_map.insert(bucket.to_string(), metadata.clone());
        sys.clear_load_failure(bucket);

        (metadata, true, Ok(()))
    }

    // Init - initializes bucket metadata system for all buckets.
    pub async fn initialize(self: &Arc<Self>, ctx: &Ctx, buckets: Vec<String>, obj_api: Option<Arc<dyn ObjectLayer>>) -> Result<()> {
        if obj_api.is_none() {
            return Err(PeerError::ServerNotInitialized.into());
        }

        *self.obj_api.write() = obj_api;

        // Load bucket metadata sys.
        self.init(ctx, buckets).await;
        Ok(())
    }

    // concurrently load bucket metadata to speed up loading bucket metadata.
    pub async fn concurrent_load(&self, ctx: &Ctx, buckets: &[String]) {
        let obj_api = self.obj_api.read().clone().unwrap();
        // TODO(port): Go uses errgroup.WithNErrs + g.Go; emulated with join_all
        let results = futures::future::join_all(buckets.iter().map(|bucket| self.load_staggered(ctx, &obj_api, bucket))).await;

        let mut loaded: Vec<(&String, BucketMetadata)> = Vec::new();
        let mut failed: Vec<&String> = Vec::new();
        for (bucket, result) in buckets.iter().zip(results) {
            match result {
                Ok(metadata) => loaded.push((bucket, metadata)),
                Err(error) => {
                    internal_log_once_if(ctx, anyhow!("Unable to load bucket metadata, will be retried: {error}"),
                        &("load-bucket-metadata-".to_string() + bucket), &[logger::WARNING_KIND]);
                    failed.push(bucket);
                }
            }
        }

        // Hold lock here to update in-memory map at once,
        // instead of serializing the Go routines.
        {
            let mut sys = self.rw_mutex.write();
            for bucket in failed {
                sys.note_load_failure(bucket);
            }
            for (bucket, metadata) in &loaded {
                sys.clear_load_failure(bucket);
                sys.metadata_map.insert((*bucket).clone(), metadata.clone());
            }
        }

        for (bucket, metadata) in &loaded {
            self.notify.event_notifier.set(bucket, metadata);   // set notification targets
            self.repl.bucket_target_sys.set(bucket, metadata); // set remote replication targets
        }
    }

    // Loads the metadata of one bucket at startup, after a random pause.
    async fn load_staggered(&self, ctx: &Ctx, obj_api: &Arc<dyn ObjectLayer>, bucket: &str) -> Result<BucketMetadata> {
        // Sleep and stagger to avoid blocked CPU and thundering
        // herd upon start up sequence.
        let jitter_nanos: u64 = rand::rng().random_range(0..Duration::from_millis(100).as_nanos() as u64);
        tokio::time::sleep(Duration::from_millis(25) + Duration::from_nanos(jitter_nanos)).await;

        let _ = obj_api.heal_bucket(ctx, bucket, admin_types::HealOpts { recreate: true, ..Default::default() }).await;
        load_bucket_metadata(self.app, ctx, obj_api, bucket).await
    }

    pub async fn refresh_buckets_metadata_loop(&self, ctx: &Ctx) {
        const BUCKET_METADATA_REFRESH: Duration = Duration::from_secs(15 * 60);
        self.refresh_buckets_metadata_every(ctx, BUCKET_METADATA_REFRESH).await;
    }

    // Refreshes the metadata of all buckets once per period until the context ends.
    pub async fn refresh_buckets_metadata_every(&self, ctx: &Ctx, period: Duration) {
        let obj_api = self.obj_api.read().clone().unwrap();
        let sleeper = new_dynamic_sleeper(2.0, Duration::from_millis(150), false);

        let mut ticker = tokio::time::interval_at(tokio::time::Instant::now() + period, period);
        loop {
            tokio::select! {
                _ = ctx.cancelled() => {
                    return;
                }
                _ = ticker.tick() => {
                    self.refresh_all_buckets(ctx, &obj_api, &sleeper).await;
                }
            }
        }
    }

    // One pass over the buckets on disk: the resident ones that are gone from disk are dropped,
    // and the rest are loaded again, paced by the sleeper.
    async fn refresh_all_buckets(&self, ctx: &Ctx, obj_api: &Arc<dyn ObjectLayer>, sleeper: &Arc<DynamicSleeper>) {
        let buckets = match obj_api.list_buckets(ctx, BucketOptions { no_metadata: true, ..Default::default() }).await {
            Ok(buckets) => buckets,
            Err(error) => {
                internal_log_if(ctx, error, &[logger::WARNING_KIND]);
                return;
            }
        };

        // Handle if we have some buckets in-memory those are stale.
        // first delete them and then replace the newer state()
        // from disk.
        let mut disk_buckets = set::create_string_set(Vec::<String>::new());
        for bucket in buckets.iter() {
            disk_buckets.add_entry(bucket.name.clone());
        }
        self.remove_stale_buckets(&disk_buckets);

        for bucket in &buckets {
            let wait = sleeper.timer(ctx);
            self.refresh_bucket(ctx, obj_api, &bucket.name).await;
            wait.await; // wait to proceed to next entry.
        }
    }

    // Replaces the resident metadata of a bucket with the one on disk when that is newer.
    async fn refresh_bucket(&self, ctx: &Ctx, obj_api: &Arc<dyn ObjectLayer>, bucket: &str) {
        let metadata = match load_bucket_metadata(self.app, ctx, obj_api, bucket).await {
            Ok(metadata) => metadata,
            Err(error) => {
                internal_log_if(ctx, error, &[logger::WARNING_KIND]);
                self.rw_mutex.write().note_load_failure(bucket);
                return;
            }
        };

        let updated = {
            let mut sys = self.rw_mutex.write();
            // Update if the bucket metadata in the memory is older than on-disk one
            let resident_update = sys.metadata_map.get(bucket).map(BucketMetadata::last_update).unwrap_or_default();
            let updated = resident_update < metadata.last_update();
            if updated {
                sys.metadata_map.insert(bucket.to_string(), metadata.clone());
            }
            sys.clear_load_failure(bucket);
            updated
        };

        if updated {
            self.notify.event_notifier.set(bucket, &metadata);
            self.repl.bucket_target_sys.set(bucket, &metadata);
        }
    }

    // Initialized indicates if bucket metadata sys is initialized atleast once.
    pub fn initialized(&self) -> bool {
        let sys = self.rw_mutex.read();

        sys.initialized
    }

    // Loads bucket metadata for all buckets into BucketMetadataSys.
    pub async fn init(self: &Arc<Self>, ctx: &Ctx, mut buckets: Vec<String>) {
        let count = self.app.rt.endpoints.read().es_count() * 10;
        loop {
            if buckets.len() < count {
                self.concurrent_load(ctx, &buckets).await;
                break;
            }
            self.concurrent_load(ctx, &buckets[..count]).await;
            buckets = buckets[count..].to_vec();
        }

        {
            let mut sys = self.rw_mutex.write();
            sys.initialized = true;
        }

        if self.app.rt.is_dist_erasure.load(std::sync::atomic::Ordering::SeqCst) {
            // Go uses `go sys.refreshBucketsMetadataLoop(ctx)`
            spawn_metadata_refresh(self.clone(), ctx.clone());
        }
    }

    // Reset the state of the BucketMetadataSys.
    pub fn reset(&self) {
        let mut sys = self.rw_mutex.write();
        sys.metadata_map.clear();
        sys.load_failed.clear();
    }
}

// NewBucketMetadataSys - creates the bucket metadata system of the given state; it reports to its notifiers.
pub fn new_bucket_metadata_sys(app: &'static AppState) -> BucketMetadataSys {
    new_bucket_metadata_sys_over(app, app.rt.sys_dirs())
}

// NewBucketMetadataSysOver - creates a bucket metadata system over the given state and system directory.
pub fn new_bucket_metadata_sys_over(app: &'static AppState, sys_dirs: SysDirs) -> BucketMetadataSys {
    BucketMetadataSys {
        app,
        obj_api: RWMutex::new(None),
        rw_mutex: RWMutex::new(BucketMetadataSysData::default()),
        group: Arc::new(BucketLoads::default()),
        notify: &app.notify,
        repl: &app.repl,
        sys: sys_dirs,
    }
}

/// The refresh loop of the bucket metadata of a distributed setup, supervised: a panic restarts it.
fn spawn_metadata_refresh(sys: Arc<BucketMetadataSys>, ctx: Ctx) {
    spawn_supervised("bucket metadata refresh", ctx.to_token(), move || {
        let (sys, ctx) = (sys.clone(), ctx.clone());
        async move { sys.refresh_buckets_metadata_loop(&ctx).await }
    });
}
