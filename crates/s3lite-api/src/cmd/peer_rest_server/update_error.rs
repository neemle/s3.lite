
/// In-place update failures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub(crate) enum UpdateError {
    #[error("s3.lite in-place updates are disabled; use a package, image, or orchestrator upgrade")]
    InplaceDisabled,
}
