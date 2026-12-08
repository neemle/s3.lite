
/// The engine host of these tests: the defaults, with the upstream system directory of the reference volumes they
/// migrate.
pub(super) struct LegacyHost;

impl s3lite_erasure::env::EngineHost for LegacyHost {
    fn sys_dirs(&self) -> s3lite_kernel::domain::kernel::sysdirs::SysDirs {
        s3lite_kernel::domain::kernel::sysdirs::SysDirs::for_vendor(&crate::compat::compat_vendor())
    }
}
