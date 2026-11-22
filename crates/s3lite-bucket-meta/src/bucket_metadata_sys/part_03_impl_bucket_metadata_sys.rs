use s3lite_service_core::cmd::AppState;
use std::sync::Arc;
use s3lite_service_core::cmd::BucketLoads;
use s3lite_service_core::cmd::BucketMetadataSys;
use s3lite_service_core::cmd::BucketMetadataSysData;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_rt::supervisor::spawn_supervised;
use parking_lot::RwLock as RWMutex;
use rand::RngExt;
use s3lite_ctx::Ctx;
use s3lite_admin_types as admin_types;
use s3lite_s3client::pkg::set;
use s3lite_service_core::internal::logger;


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

