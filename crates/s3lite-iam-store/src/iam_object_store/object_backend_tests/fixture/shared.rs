use super::{MemoryObjects, SysDirs};
use s3lite_kernel::domain::kernel::vendor::Vendor;

mod default_vendor;

impl MemoryObjects {
    /// A volume that the original server reads too (its system directory is not the product's own).
    pub(crate) fn shared() -> Self {
        Self { sys_dirs: SysDirs::for_vendor(&Vendor::new("acme").unwrap()), ..Default::default() }
    }
}
