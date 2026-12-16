use super::{MemoryObjects, SysDirs};
use s3lite_kernel::domain::kernel::vendor::Vendor;
use std::sync::Mutex;

impl MemoryObjects {
    /// A volume of the default vendor whose system directory is built from the profile itself, so that no test reads or
    /// fixes the process-global profile.
    pub(crate) fn of_default_vendor() -> Self {
        Self {
            sys_dirs: SysDirs::for_vendor(&Vendor::default()),
            records: Mutex::default(),
            locks: Mutex::default(),
            read_failure: Mutex::default(),
            delete_failure: Mutex::default(),
            write_failure: Mutex::default(),
            walk_failure: Mutex::default(),
            next_walk_item: Mutex::default(),
        }
    }
}
