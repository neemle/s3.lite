use s3lite_ctx::Ctx;
use crate::internal::config;

/// The inputs of one dynamic-config application (keeps the per-group methods within the parameter limit).
pub struct ApplyArgs<'x> {
    pub ctx: &'x Ctx,
    pub server_config: &'x config::Config,
    /// Erasure stripe size of each pool (`ObjectLayer::SetDriveCounts`).
    pub drive_counts: Vec<i32>,
    /// `ObjectLayer::Legacy`.
    pub legacy: bool,
}
