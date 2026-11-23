use s3lite_api::cmd::*;
use s3lite_types::cmd::*;
use s3lite_erasure::cmd::*;
use s3lite_time::Timestamp;
use chrono::DateTime;
use serde_json::Value;
use std::path::PathBuf;

/// The engine host of these tests: the defaults, with the upstream system directory of the Go volumes they migrate.
pub(super) struct LegacyHost;

impl s3lite_erasure::env::EngineHost for LegacyHost {
    fn sys_dirs(&self) -> s3lite_kernel::domain::kernel::sysdirs::SysDirs {
        s3lite_kernel::domain::kernel::sysdirs::SysDirs::new(".minio.sys").unwrap()
    }
}
