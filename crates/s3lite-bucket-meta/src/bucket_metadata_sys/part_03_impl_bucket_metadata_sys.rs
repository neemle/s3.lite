use s3lite_service_core::cmd::HostPorts;
use crate::cmd::AppState;
use std::sync::Arc;
use crate::cmd::BucketLoads;
use crate::cmd::BucketMetadataSys;
use crate::cmd::BucketMetadataSysData;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use parking_lot::RwLock as RWMutex;


// NewBucketMetadataSys - creates the bucket metadata system of the given state; it reports to its notifiers.
pub fn new_bucket_metadata_sys(app: &'static AppState) -> BucketMetadataSys {
    let host = HostPorts::of(app);
    new_bucket_metadata_sys_over(app, host.node.sys_dirs())
}

// NewBucketMetadataSysOver - creates a bucket metadata system over the given state and system directory.
pub fn new_bucket_metadata_sys_over(app: &'static AppState, sys_dirs: SysDirs) -> BucketMetadataSys {
    BucketMetadataSys { host: HostPorts::of(app), 
        app,
        obj_api: RWMutex::new(None),
        rw_mutex: RWMutex::new(BucketMetadataSysData::default()),
        group: Arc::new(BucketLoads::default()),
        notify: &app.notify,
        repl: &app.repl,
        sys: sys_dirs,
    }
}

