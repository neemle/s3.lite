use s3lite_kernel::domain::kernel::color;

// ilmVersionsRemoved is the audit tag with the number of versions that an
// expiry of all versions removed; ilmPartial marks one that began to delete
// and did not finish.
pub const ILM_VERSIONS_REMOVED: &str = "ilm-versions-removed";

pub const ILM_PARTIAL: &str = "ilm-partial";

pub static APPLY_ACTIONS_LOG_PREFIX: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| color::green("applyActions:"));
