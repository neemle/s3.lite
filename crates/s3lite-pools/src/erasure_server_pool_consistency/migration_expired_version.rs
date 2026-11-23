use crate::*;
use s3lite_time::Timestamp;
use crate::internal::bucket::lifecycle;

#[derive(Clone, Default)]
pub struct MigrationExpiredVersion {
    pub version: FileInfo,
    pub event: lifecycle::Event,
    pub lifecycle_updated_at: Timestamp,
    pub source: LcEventSrc,
}
