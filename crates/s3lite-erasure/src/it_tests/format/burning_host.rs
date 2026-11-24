use crate::it_tests::common::*;

/// A host whose multipart tree cannot be moved: the drive "is on fire".
pub(super) struct BurningHost;

impl crate::env::EngineHost for BurningHost {
    fn sys_dirs(&self) -> s3lite_kernel::domain::kernel::sysdirs::SysDirs {
        sys()
    }
    fn rename_all(&self, _source: &str, _destination: &str, _base_dir: &str) -> anyhow::Result<()> {
        Err(anyhow::anyhow!("drive is on fire"))
    }
}
